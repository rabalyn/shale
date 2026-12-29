//! The fit of a note to a kind without a container (TEX-063).

use super::fit::*;
use super::sets::*;

fn kind(mapping: &str) -> KindManifest {
    KindManifest::parse(&format!(
        "name = \"x\"\nmapping = \"{mapping}\"\nclass = \"scrbook\"\n[[fields]]\nkey = \"title\"\ncommand = \"title\"\nrequired = true\n[[fields]]\nkey = \"author\"\ncommand = \"author\"\nrequired = true\n[[fields]]\nkey = \"date\"\ncommand = \"date\"\nrequired = true\ndefault = \"\\\\today\"\n[[fields]]\nkey = \"extra\"\ncommand = \"extra\"\n"
    ))
    .unwrap()
}

// spec: TEX-063
#[test]
fn tex_063_a_note_made_for_a_kind_fits_it_and_a_note_without_a_field_or_heading_says_what_is_missing() {
    let s = SetSettings::default();
    let book = kind("book");
    let made = "---\nlatex-template: hs/thesis\ntitle: T\nauthor: A\n---\n# One\n";
    assert_eq!(fit(made, "hs", "thesis", &book, &s), Fit::MadeFor);
    assert_eq!(fit(made, "hs", "other", &book, &s), Fit::MadeForOther("hs/thesis".into()), "named for another kind");
    assert_eq!(fit(made, "other", "thesis", &book, &s), Fit::MadeForOther("hs/thesis".into()), "named for another set");
    assert_eq!(fit(made, "other", "thesis", &book, &s).text(), "made for hs/thesis");
    assert_eq!(fit("---\ntitle: T\nauthor: A\n---\n# One\n", "hs", "thesis", &book, &s), Fit::Fits, "names no template");
    assert_eq!(fit("---\ntitle: T\n---\n# One\n", "hs", "thesis", &book, &s), Fit::Missing("author".into()), "a required field without a value");
    assert_eq!(fit("---\ntitle: T\nauthor:\n---\n# One\n", "hs", "thesis", &book, &s).text(), "missing: author", "an empty value is none");
    assert_eq!(fit("---\ntitle: T\n---\n# One\n", "hs", "thesis", &book, &SetSettings { author: "Ada".into(), ..s.clone() }), Fit::Fits, "the set's author fills it");
    assert_eq!(fit("---\nlatex-template: x/y\ntitle: T\n---\n# One\n", "hs", "thesis", &book, &s), Fit::Missing("author".into()), "missing stays first, also for a note made for another kind");
    assert_eq!(fit("---\ntitle: T\nauthor: A\n---\n## Only a section\n```\n# not a heading\n```\n", "hs", "thesis", &book, &s), Fit::Missing("# chapter headings".into()));
    assert_eq!(fit("# One\n", "hs", "thesis", &book, &s), Fit::Missing("title, author".into()));
    // slides: frames are `##`, a deck of `#` only is fine, `###` alone is not
    let beamer = kind("beamer");
    let deck = |body: &str| format!("---\ntitle: T\nauthor: A\n---\n{body}");
    assert_eq!(fit(&deck("# Title\n## Frame\n"), "hs", "b", &beamer, &s), Fit::Fits);
    assert_eq!(fit(&deck("# A\n# B\n"), "hs", "b", &beamer, &s), Fit::Fits);
    assert_eq!(fit(&deck("### Deep\n"), "hs", "b", &beamer, &s), Fit::Missing("## frame headings".into()));
    assert_eq!(fit(&deck("Text only\n"), "hs", "b", &beamer, &s), Fit::Missing("## frame headings".into()));
    // other mappings ask nothing of the headings
    assert_eq!(fit(&deck("Text\n"), "hs", "a", &kind("article"), &s), Fit::Fits);
}

// spec: TEX-070
#[test]
fn tex_070_a_title_heading_over_frames_is_no_chapter_so_a_slides_note_is_no_book() {
    let s = SetSettings::default();
    let book = kind("book");
    let slides = "---\nlatex-template: hs/slides\ntitle: Talk\nauthor: A\n---\n# Talk\n\n## Outline\n\n## Results\n";
    assert_eq!(fit(slides, "hs", "thesis", &book, &s), Fit::Missing("# chapter headings".into()), "the first # only says the title again");
    assert_eq!(fit(slides, "hs", "b", &kind("beamer"), &s), Fit::MadeForOther("hs/slides".into()), "it is still a deck");
    // a # that is not the title is a chapter, also when it is the only one, and the title may differ in case
    assert_eq!(fit("---\ntitle: T\nauthor: A\n---\n# One\n## Sec\n", "hs", "thesis", &book, &s), Fit::Fits);
    assert_eq!(fit("---\ntitle: My Work\nauthor: A\n---\n# my work\n# One\n", "hs", "thesis", &book, &s), Fit::Fits);
    assert_eq!(fit("---\ntitle: My Work\nauthor: A\n---\n## Sec\n# My Work\n", "hs", "thesis", &book, &s), Fit::Fits, "only the first heading is the title heading");
    assert_eq!(fit("---\ntitle: My Work\nauthor: A\n---\n# My Work\n", "hs", "thesis", &book, &s), Fit::Missing("# chapter headings".into()));
}

// spec: TEX-064
#[test]
fn tex_064_every_fit_has_a_mark_and_a_hover_text_that_names_the_other_kind_or_what_is_missing() {
    let marks: Vec<&str> = [Fit::MadeFor, Fit::Fits, Fit::MadeForOther("hs/b".into()), Fit::Missing("author".into())].iter().map(|f| f.mark()).collect();
    assert_eq!(marks, ["\u{2605}", "\u{2713}", "\u{25cb}", "\u{26a0}"]);
    assert_eq!(Fit::MadeFor.hover(), "The note was made for this kind");
    assert_eq!(Fit::Fits.hover(), "The note has what this kind needs");
    assert_eq!(Fit::MadeForOther("hs/b".into()).hover(), "The note was made for hs/b; it can still be exported with this kind");
    assert_eq!(Fit::Missing("author".into()).hover(), "The note is missing: author");
}

// spec: TEX-090
#[test]
fn tex_090_a_placeholder_value_counts_as_missing_and_is_named_by_the_warning() {
    for yes in ["<Title>", "  <Titel der Arbeit> ", "<Sheet number>"] {
        assert!(is_placeholder(yes), "{yes}");
    }
    for no in ["", "<>", "Title", "Sheet <n>", "<a> and <b>", "<b>bold</b>", "a < b > c"] {
        assert!(!is_placeholder(no), "{no}");
    }
    let s = SetSettings::default();
    let book = kind("book");
    let starter = "---\nlatex-template: hs/thesis\ntitle: <Title>\nauthor: <Author>\n---\n# One\n";
    assert_eq!(fit(starter, "hs", "thesis", &book, &s), Fit::Missing("title, author".into()), "a fresh starter is not made for its kind until its fields are filled in");
    assert_eq!(fit(&starter.replace("<Title>", "Real"), "hs", "thesis", &book, &s), Fit::Missing("author".into()));
    assert_eq!(fit(&starter.replace("<Title>", "Real").replace("<Author>", "Ada"), "hs", "thesis", &book, &s), Fit::MadeFor);
    // a list of values: one real one fills the field, placeholders alone do not
    let two = "---\ntitle: T\nauthor:\n  - <Author>\n  - Ada\n---\n# One\n";
    assert_eq!(fit(two, "hs", "thesis", &book, &s), Fit::Fits);
    assert_eq!(fit(&two.replace("Ada", "<Second>"), "hs", "thesis", &book, &s), Fit::Missing("author".into()));
    // the set's author fills a placeholder author
    assert_eq!(fit(&starter.replace("<Title>", "T"), "hs", "thesis", &book, &SetSettings { author: "Ada".into(), ..s }), Fit::MadeFor);
}

// spec: TEX-093
#[test]
fn tex_093_a_note_with_more_words_than_the_kind_holds_is_too_long_whatever_it_was_made_for() {
    let s = SetSettings::default();
    let poster = KindManifest::parse("name = \"P\"\nmapping = \"poster\"\nclass = \"tudaposter\"\nmax_words = 5\nmax_pages = 1\n[[fields]]\nkey = \"title\"\ncommand = \"title\"\nrequired = true\n").unwrap();
    assert_eq!((poster.max_words, poster.max_pages), (5, 1));
    let note = |body: &str| format!("---\nlatex-template: hs/p\ntitle: T\n---\n{body}");
    assert_eq!(fit(&note("one two three four five\n"), "hs", "p", &poster, &s), Fit::MadeFor, "the front matter is not counted, and the limit itself fits");
    let long = fit(&note("one two three four\n\n## Five\nsix\n"), "hs", "p", &poster, &s);
    assert_eq!(long, Fit::TooLong(7, 5));
    assert_eq!((long.mark(), long.text()), ("\u{26a0}", "too long: 7 words, at most 5".to_string()));
    assert!(long.hover().contains("7 words") && long.hover().contains("holds about 5"), "{}", long.hover());
    assert_eq!(long.too_long(), Some(long.hover()));
    assert_eq!(Fit::Fits.too_long(), None);
    // a missing field is still named first; a kind without a limit has none
    assert_eq!(fit("---\n---\none two three four five six\n", "hs", "p", &poster, &s), Fit::Missing("title".into()));
    assert_eq!(fit("---\ntitle: T\nauthor: A\n---\none two three four five six seven\n", "hs", "thesis", &kind("article"), &s), Fit::Fits);
}

// spec: BOOK-031, TEX-063
#[test]
fn book_031_a_chapter_fits_with_the_fields_of_its_book_note_and_its_own_properties_first() {
    let s = SetSettings::default();
    let book = kind("book");
    let props = |text: &str| crate::markdown::front_matter_values(text);
    let note = props("---\nlatex-template: hs/thesis\ntitle: The Book\nauthor: Ada\n---\n");
    let chapter = "# One\n\ntext\n";
    assert_eq!(fit(chapter, "hs", "thesis", &book, &s), Fit::Missing("title, author".into()), "on its own it has nothing");
    assert_eq!(fit_in_book(chapter, &note, "hs", "thesis", &book, &s), Fit::MadeFor, "the book's fields and template are the chapter's");
    assert_eq!(fit_in_book(chapter, &note, "hs", "other", &book, &s), Fit::MadeForOther("hs/thesis".into()));
    // the chapter's own value wins, an empty one is none
    let own = "---\nauthor: Bob\nlatex-template: hs/other\n---\n# One\n";
    assert_eq!(fit_in_book(own, &note, "hs", "other", &book, &s), Fit::MadeFor);
    assert_eq!(fit_in_book("---\nauthor:\n---\n# One\n", &note, "hs", "thesis", &book, &s), Fit::MadeFor);
    // what the book lacks too is still missing
    let bare = props("---\ntitle: The Book\n---\n");
    assert_eq!(fit_in_book(chapter, &bare, "hs", "thesis", &book, &s), Fit::Missing("author".into()));
}
