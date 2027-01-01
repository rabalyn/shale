//! Real builds of the pages of notes with raw HTML (SITE-103, SITE-104, #1462): the text below an opener that is never closed stays
//! on the page, and a link or picture in an HTML block is an `<a>` or `<img>` at the address of the site. The pages are read as a
//! browser reads them (`page_view_tests.rs`), not searched for a word. Hugo is an external program (BUILD-018): a test skips with a
//! printed note when it is missing.

use super::cli::{export, Args};
use super::hugo_tests::{build, html, hugo_here};
use super::page_view_tests::{from_content, shows, visible_text};
use super::test_support::Fixture;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;
use std::path::PathBuf;

/// The openers that are never closed (also the list of the unit tests): a comment, a processing instruction, a declaration, a
/// CDATA section, and the elements of which a start tag without an end tag hides the page.
const OPENERS: &[&str] = &[
    "<!-- open",
    "<?php open",
    "<!DOCTYPE open",
    "<![CDATA[ open",
    "<script>",
    "<style>",
    "<textarea>",
    "<pre>",
    "<title>",
    "<iframe>",
    "<noembed>",
    "<noframes>",
    "<noscript>",
    "<template>",
    "<select>",
    "<object>",
    "<video>",
    "<audio>",
    "<canvas>",
    "<svg>",
    "<math>",
    "<plaintext>",
    "<details>",
    "<dialog>",
    "<datalist>",
    "<progress>",
    "<meter>",
    "<div class=\"never",
    "<table",
];

fn pic() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon/shale-256.png")).unwrap()
}

/// Export `f` and build it with `hugo` and these more arguments, into `public-more` (no check of what Hugo says, which `build` makes).
fn built_with(f: &Fixture, more: &[&str]) -> PathBuf {
    export(
        &Args { data_dir: None, vault: f.dir.clone(), out: f.out(), dry_run: false, no_notices: false },
        &[],
        &crate::shapes::makers::Lookup::new(Default::default(), Vec::new()),
        false,
        &Default::default(),
        &mut Vec::new(),
        &mut Vec::new(),
    )
    .unwrap();
    let public = f.root.join("public-more");
    let mut hugo = crate::program::unconfined("hugo", crate::program::Why::TestOnly);
    hugo.arg("--source").arg(f.out()).arg("--destination").arg(&public).arg("--noBuildLock").env("HUGO_CACHEDIR", f.root.join("hugo-cache"));
    for a in more {
        hugo.arg(a);
    }
    let run = hugo.output().unwrap();
    assert!(run.status.success(), "hugo failed:\n{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    public
}

// spec: SITE-103
#[test]
fn site_103_the_words_below_an_opener_that_is_never_closed_are_on_the_page_in_a_line_a_paragraph_a_quote_and_a_list() {
    if !hugo_here() {
        return;
    }
    let f = Fixture::with("h103a", "\"all_notes\": true", &[]);
    let mut cases = Vec::new();
    for (k, opener) in OPENERS.iter().enumerate() {
        let forms = [format!("{opener}\n\nbelow{k}zero words\n"), format!("A line\n{opener}\nbelow{k}one words\n"), format!("> {opener}\n> below{k}two words\n\nafter\n"), format!("- {opener}\n  below{k}three words\n\nafter\n")];
        for (n, text) in forms.iter().enumerate() {
            let name = format!("Case{k}x{n}");
            f.file(&format!("{name}.md"), text);
            cases.push((name, *opener, format!("below{k}{}", ["zero", "one", "two", "three"][n])));
        }
    }
    let links: String = cases.iter().map(|(n, _, _)| format!("[[{n}]] ")).collect();
    f.file("Back.md", &format!("{links}\n"));
    f.file("Prose.md", "\"Quoted\" -- prose\n");
    let said = f.export().warnings;
    let (public, _) = build(&f);
    for (name, opener, word) in &cases {
        let page = html(&public, &name.to_lowercase());
        assert!(shows(&page, word), "{name}: {word} is hidden by {opener}:\n{}", from_content(&page));
        // the rest of the page: the panel under the note
        assert!(shows(&page, "Linked from"), "{name}: the rest of the page is hidden by {opener}");
        // the opener is shown as the characters it is
        assert!(shows(&page, opener), "{name}: {opener} is not shown as characters:\n{}", from_content(&page));
        assert!(said.iter().any(|w| (w.starts_with(&format!("{name}.md: ")) || w.starts_with(&format!("“{name}.md”"))) && w.contains("never closed")), "{name}: a warning names the note: {said:?}");
    }
    let prose = html(&public, "prose");
    assert!(shows(&prose, "“Quoted” – prose"), "{}", from_content(&prose));
}

// spec: SITE-103, EDIT-188
#[test]
fn site_103_what_is_closed_keeps_its_meaning_and_what_follows_it_is_on_the_page() {
    if !hugo_here() {
        return;
    }
    let note = "<script>var closedscript = 1;</script> after script\n\n<textarea>boxtext</textarea>\n\nafter textarea\n\n<style>.x { color: red }</style>\n\nafter style\n\n\
        <svg width=\"1\" height=\"1\"><title>t</title></svg> after svg\n\n<video src=\"v.mp4\"></video> after video\n\n<details>\n<summary>Sum</summary>\n\nInside *em*\n\n</details>\n\nthe end\n";
    let f = Fixture::with("h103b", "\"all_notes\": true", &[("N.md", note), ("Back.md", "[[N]]\n")]);
    let (public, _) = build(&f);
    let page = html(&public, "n");
    for kept in [
        "<script>var closedscript = 1;</script>",
        "<textarea>boxtext</textarea>",
        "<style>.x { color: red }</style>",
        "<svg width=\"1\" height=\"1\"><title>t</title></svg>",
        // (a file that the vault does not have is no address of the site: the attribute is out, SITE-107)
        "<video></video>",
        "<strong>Sum</strong>",
        "<em>em</em>",
    ] {
        assert!(page.contains(kept), "{kept}: {page}");
    }
    assert!(!from_content(&page).contains("<details>") && !from_content(&page).contains("<summary>"), "{page}");
    for word in ["after script", "after textarea", "after style", "after svg", "after video", "the end", "Linked from"] {
        assert!(shows(&page, word), "{word} is hidden: {}", from_content(&page));
    }
}

// spec: SITE-104
#[test]
fn site_104_a_picture_tag_and_links_in_html_blocks_are_at_the_address_of_the_site_also_below_a_path() {
    if !hugo_here() {
        return;
    }
    let note = "<p align=\"center\"><img src=\"pic.png\" alt=\"Sea &amp; sky\" width=\"300\" height=\"200\" title=\"A title\" class=\"c d\" style=\"float: left\" onerror=\"boom()\"></p>\n\n\
        <picture>\n<source srcset=\"pic.png\">\n<img src=\"pic.png\" alt=\"Pic\">\n</picture>\n\n\
        <div>\nSee [[Other]], [[Other#Head|the *head*]], [a_b](Other.md) and [[Hidden]] and ![[pic.png|Cap|200]] and [x](javascript:alert(1)) and ![[pic.png|a \"q\" }} >}} `x` <script>alert(1)</script>|100]] done\n</div>\n\n\
        > <div>[[Other]] in a quote</div>\n\n- item\n  <div>[[Other]] in an item</div>\n\nand a paragraph [[Other]] ![[pic.png]]\n";
    for (tag, rules, base) in [("h104a", "\"all_notes\": true", ""), ("h104b", "\"all_notes\": true, \"site_address\": \"https://host.example/wiki\"", "/wiki")] {
        let f = Fixture::with(tag, rules, &[("N.md", note), ("Other.md", "# Other\n\n## Head\n\nx\n"), ("Hidden.md", "---\npublish: false\n---\nHidden.\n")]);
        f.bytes("pic.png", &pic());
        let (public, _) = build(&f);
        let page = html(&public, "n");
        let content = from_content(&page);
        let want = |s: String| assert!(content.contains(&s), "{s} is missing: {content}");
        let closing_braces = "}}";
        want(format!("<p align=\"center\"><img src=\"{base}/media/files/pic.png\" alt=\"Sea &amp; sky\" width=\"300\" height=\"200\" title=\"A title\" class=\"c d\" style=\"float: left\" loading=\"lazy\"></p>"));
        want(format!("<picture>\n<source srcset=\"{base}/media/files/pic.png\">\n<img src=\"{base}/media/files/pic.png\" alt=\"Pic\" loading=\"lazy\">\n</picture>"));
        want(format!("See <a href=\"{base}/other/\">Other</a>, <a href=\"{base}/other/#head\">the *head*</a>, <a href=\"{base}/other/\">a_b</a> and Hidden and <img src=\"{base}/media/files/pic.png\" alt=\"Cap\" width=\"200\" loading=\"lazy\"> and x and <img src=\"{base}/media/files/pic.png\" alt=\"a &#34;q&#34; {closing_braces} &gt;{closing_braces} `x` &lt;script&gt;alert(1)&lt;/script&gt;\" width=\"100\" loading=\"lazy\"> done"));
        want(format!("<blockquote>\n<div><a href=\"{base}/other/\">Other</a> in a quote</div>"));
        want(format!("<div><a href=\"{base}/other/\">Other</a> in an item</div>"));
        want(format!("and a paragraph <a href=\"{base}/other/\">Other</a> <img src=\"{base}/media/files/pic.png\" alt=\"\" loading=\"lazy\">"));
        // the hostile alt text is text, in the alt attribute, and the page goes on; a link of another scheme is its text
        assert!(!content.contains("<script>alert") && !content.contains("onerror") && !content.contains("boom") && !content.contains("![") && !content.contains("](") && !content.contains("javascript"), "{content}");
        assert!(shows(&page, " done"), "{}", visible_text(content));
        assert!(public.join("media/files/pic.png").is_file());
    }
}

// spec: SITE-104
#[test]
fn site_104_the_pages_are_the_same_when_hugo_minifies_them_and_a_feed_has_the_addresses_of_the_site() {
    if !hugo_here() {
        return;
    }
    let note = "<div>\nSee [[Other]] and ![[pic.png|Cap|200]] and [x](javascript:alert(1))\n</div>\n\n<svg>\nbelow words\n";
    let f = Fixture::with("h104c", "\"all_notes\": true, \"site_address\": \"https://host.example/wiki\"", &[("N.md", note), ("Other.md", "Other.\n"), ("Back.md", "[[N]]\n")]);
    f.bytes("pic.png", &pic());
    let public = built_with(&f, &["--minify"]);
    let page = std::fs::read_to_string(public.join("n/index.html")).unwrap();
    assert!(page.contains("href=/wiki/other/>Other</a>") && page.contains("src=/wiki/media/files/pic.png"), "{page}");
    assert!(shows(&page, "below words") && shows(&page, "Linked from"), "{}", from_content(&page));
    // the same with the feed on (the theme switches it off): Hugo writes the content of a page into it, with the shortcodes expanded
    let config = std::fs::read_to_string(f.out().join("hugo.toml")).unwrap();
    assert!(config.contains("disableKinds = [\"RSS\"]"), "{config}");
    assert!(config.contains("home = [\"HTML\", \"Graph\", \"SiteTree\"]"), "{config}");
    std::fs::write(f.out().join("hugo.toml"), config.replace("disableKinds = [\"RSS\"]", "disableKinds = []").replace("home = [\"HTML\", \"Graph\", \"SiteTree\"]", "home = [\"HTML\", \"Graph\", \"SiteTree\", \"RSS\"]")).unwrap();
    let run = crate::program::unconfined("hugo", crate::program::Why::TestOnly)
        .arg("--source")
        .arg(f.out())
        .arg("--destination")
        .arg(f.root.join("public-feed"))
        .arg("--noBuildLock")
        .env("HUGO_CACHEDIR", f.root.join("hugo-cache"))
        .output()
        .unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let feed = std::fs::read_to_string(f.root.join("public-feed/index.xml")).unwrap();
    assert!(feed.contains("https://host.example/wiki/other/") && feed.contains("https://host.example/wiki/media/files/pic.png"), "{feed}");
    assert!(!feed.contains("javascript"), "{feed}");
}

// spec: SITE-104
#[test]
fn site_104_an_address_of_another_scheme_is_its_text_in_an_html_block_and_a_picture_of_the_web_stays_as_it_was_written() {
    if !hugo_here() {
        return;
    }
    let note = "<div>\n[a](Other.md) [b](https://web.example/x) ![[pic.png]] <img src=\"javascript:alert(1)\" alt=\"js\"> <img src=\"https://web.example/p.png\" alt=\"web\" onerror=\"x()\">\n</div>\n";
    let f = Fixture::with("h104d", "\"all_notes\": true", &[("N.md", note), ("Other.md", "Other.\n")]);
    f.bytes("pic.png", &pic());
    let (public, _) = build(&f);
    let page = html(&public, "n");
    let content = from_content(&page);
    assert!(content.contains("<a href=\"/other/\">a</a> [b](https://web.example/x) <img src=\"/media/files/pic.png\" alt=\"\" loading=\"lazy\"> js <img"), "{content}");
    // a picture of the web was raw HTML and is: the owner's decision (no sanitizer), the policy of the page is the defence
    assert!(content.contains("<img src=\"https://web.example/p.png\" alt=\"web\" onerror=\"x()\">"), "{content}");
    assert!(!content.contains("javascript:"), "{content}");
}

// ---- the property: no word is lost without a warning ----

/// One part of a generated note.
#[derive(Debug, Clone)]
enum Part {
    Word,
    Blank,
    Opener(usize),
    InlineOpener(usize),
    Closed(usize),
    Fence,
    Link,
    Picture,
    Quote(Box<Part>),
    Item(Box<Part>),
}

/// Closed constructs, with no word in them. (No `<script>`, `<style>` or `<textarea>`: an opener of those that is never closed would be closed by one of them
/// below it, and the words between are then inside it, which is what a note that does so means.)
const CLOSED: &[&str] = &["<svg><path d=\"M0 0\"/></svg>", "<div>\n</div>", "<video src=\"v.mp4\"></video>", "<details>\n<summary>S</summary>\n</details>", "<p align=\"center\">\n</p>", "<pre>\ncode\n</pre>"];

fn part() -> impl Strategy<Value = Part> {
    let leaf = prop_oneof![
        6 => Just(Part::Word),
        3 => Just(Part::Blank),
        4 => (0..OPENERS.len()).prop_map(Part::Opener),
        2 => (0..7usize).prop_map(Part::InlineOpener),
        3 => (0..CLOSED.len()).prop_map(Part::Closed),
        1 => Just(Part::Fence),
        1 => Just(Part::Link),
        1 => Just(Part::Picture),
    ];
    leaf.prop_recursive(2, 4, 1, |inner| prop_oneof![inner.clone().prop_map(|p| Part::Quote(Box::new(p))), inner.prop_map(|p| Part::Item(Box::new(p)))])
}

/// The text of a piece; the words are numbered from `words`, and each one is given back.
fn render(p: &Part, words: &mut Vec<String>, case: usize) -> String {
    match p {
        Part::Word => {
            words.push(format!("wd{case}x{}z", words.len()));
            format!("{} plain\n", words.last().unwrap())
        }
        Part::Blank => "\n".into(),
        Part::Opener(k) => format!("{}\n", OPENERS[*k]),
        Part::InlineOpener(k) => {
            words.push(format!("wd{case}x{}z", words.len()));
            format!("text <{}> {}\n", ["script", "style", "svg", "title", "textarea", "plaintext", "iframe"][*k], words.last().unwrap())
        }
        Part::Closed(k) => format!("{}\n", CLOSED[*k]),
        Part::Fence => {
            words.push(format!("wd{case}x{}z", words.len()));
            format!("```\n{} <script>\n```\n", words.last().unwrap())
        }
        Part::Link => "[[Other]] ".to_string() + "link\n",
        Part::Picture => "<img src=\"pic.png\" alt=\"p\">\n".into(),
        Part::Quote(inner) => render(inner, words, case).lines().map(|l| if l.is_empty() { ">\n".to_string() } else { format!("> {l}\n") }).collect(),
        Part::Item(inner) => render(inner, words, case).lines().enumerate().map(|(i, l)| if i == 0 { format!("- {l}\n") } else { format!("  {l}\n") }).collect(),
    }
}

// spec: SITE-103
#[test]
fn site_103_a_word_of_a_generated_note_outside_script_style_comments_and_tags_is_on_the_page_or_a_warning_names_the_note() {
    if !hugo_here() {
        return;
    }
    let mut runner = TestRunner::new(crate::property_test_support::config_with(1));
    let strategy = prop::collection::vec(part(), 1..12);
    let f = Fixture::with("h103p", "\"all_notes\": true", &[("Other.md", "Other.\n")]);
    f.bytes("pic.png", &pic());
    let mut notes: Vec<(String, Vec<String>)> = Vec::new();
    for case in 0..40 {
        let pieces = strategy.new_tree(&mut runner).unwrap().current();
        let mut words = Vec::new();
        let text: String = pieces.iter().map(|p| render(p, &mut words, case)).collect();
        f.file(&format!("Gen{case}.md"), &text);
        notes.push((format!("Gen{case}"), words));
    }
    let links: String = notes.iter().map(|(n, _)| format!("[[{n}]] ")).collect();
    f.file("Back.md", &format!("{links}\n"));
    let said = f.export().warnings;
    let (public, _) = build(&f);
    let mut checked = 0;
    for (name, words) in &notes {
        let page = html(&public, &name.to_lowercase());
        let named = said.iter().any(|w| (w.starts_with(&format!("{name}.md: ")) || w.starts_with(&format!("“{name}.md”"))) && w.contains("never closed"));
        let seen = visible_text(from_content(&page));
        for word in words.iter().map(String::as_str).chain(["Linked from"]) {
            assert!(seen.contains(word) || named, "{name}: {word} is not on the page and no warning names the note:\n{}\n{}", std::fs::read_to_string(f.dir.join(format!("{name}.md"))).unwrap(), from_content(&page));
            checked += 1;
        }
    }
    assert!(checked >= 40, "{checked}");
}
