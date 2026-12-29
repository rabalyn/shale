//! What an export writes for the addresses in the raw HTML of a note (SITE-107, #1497): the address of a published note or file is the address of the
//! site; every other one is out of the page, with the words of the tag still there, and a note that is not published, a picture that is not published and
//! the path of this computer are in no file of the site. The pages that Hugo builds from it are in `hugo_addr_tests.rs`.

use super::plan::{Content, Export};
use super::test_support::{has, page, Fixture};
use serde_json::Value;

fn body(page: &str) -> String {
    page.strip_prefix("---\n").and_then(|p| p.split_once("\n---\n")).map(|(_, b)| b.to_string()).expect("a page has front matter")
}

/// The address of the site that every `shale-url` shortcode of a text stands for, in order.
fn urls(text: &str) -> Vec<String> {
    text.match_indices("{{< shale-url \"")
        .map(|(at, open)| {
            let rest = &text[at + open.len()..];
            let code = &rest[..rest.find("\" >}}").expect("a shortcode ends")];
            let json: Value = serde_json::from_slice(&crate::encoding::base64_decode(code.as_bytes())).unwrap();
            json["dest"].as_str().unwrap().to_string()
        })
        .collect()
}

fn pic() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon/shale-256.png")).unwrap()
}

const OTHER: &str = "# Other\n\n## Head\n\nx\n";

/// The note that is not published, and the picture that only it links: the picture is not published either, because the note is of a private kind
/// (ADDON-036: a file that a private note links counts as private; one that only a note with `publish: false` links is a file like any other).
const PRIVATE_NOTE: &str = "---\ntype: email\npublish: false\n---\nSee ![[photo of Anna.png]]\n";

/// A vault with the note `N.md`, a published note `Other.md` and a published picture `pic.png`, and the private note and picture.
pub(super) fn vault(tag: &str, note: &str, more: &[(&str, &str)]) -> Fixture {
    vault_in(tag, "\"all_notes\": true", note, more)
}

/// [`vault`] with these members of `publish`.
pub(super) fn vault_in(tag: &str, rules: &str, note: &str, more: &[(&str, &str)]) -> Fixture {
    let mut files = vec![("N.md", note), ("Other.md", OTHER), ("Private/Plan für Anna.md", PRIVATE_NOTE)];
    files.extend_from_slice(more);
    let f = Fixture::with(tag, rules, &files);
    f.bytes("pic.png", &pic());
    f.bytes("Private/photo of Anna.png", &pic());
    f
}

/// What may be found in nothing the site holds: the folder and the name of the note, the name of the picture, their encoded forms, the user name of a path of
/// this computer.
pub(super) const NEVER: &[&str] = &["Private", "private", "Plan f", "Plan%20", "Anna", "anna", "photo of", "photo%20of", "%C3%BC", "%c3%bc", "für", "/home/", "C:\\", "server", "share"];

/// The names of every file of the site, and the text of its pages and data (the theme has words of its own).
pub(super) fn site_text(e: &Export) -> String {
    let mut all = String::new();
    for file in &e.files {
        all.push_str(&file.path);
        all.push('\n');
        if let (true, Content::Text(t)) = (file.path.starts_with("content/") || file.path.starts_with("data/"), &file.content) {
            all.push_str(t);
            all.push('\n');
        }
    }
    all
}

/// The summary lines about addresses that are left out.
fn held(e: &Export) -> Vec<&String> {
    e.warnings.iter().filter(|w| w.contains("left out of the page")).collect()
}

/// The tags in which an address of a note that is not published (`Private/Plan für Anna.md`) or of a picture that is not (`Private/photo of Anna.png`) can be
/// typed, in the forms that Markdown reads as a tag in a paragraph as well as in an HTML block. `@` is the word that stays.
const TAGS: &[&str] = &[
    "<a href=\"Private/Plan für Anna.md\">@</a>",
    "<a href='Private/Plan für Anna.md'>@</a>",
    "<a href=Private/Plan%20f%C3%BCr%20Anna.md>@</a>",
    "<A HREF=\"PRIVATE/PLAN FÜR ANNA.MD\">@</A>",
    "<a href=\"Private/Plan&#32;f&uuml;r Anna.md\">@</a>",
    "<a href=\"Private&#47;Plan f&#252;r Anna.md\">@</a>",
    "<a href=\"Private/Plan f&#xFC;r Anna&#46;md\">@</a>",
    "<a href=\"Private&sol;Plan f&#xfc;r Anna.md\">@</a>",
    "<a href=\"Private%252FPlan%2520f%25C3%25BCr%2520Anna.md\">@</a>",
    "<a href=\"Public/../Private/Plan für Anna.md\">@</a>",
    "<a href=\"./Private/Plan für Anna.md\">@</a>",
    "<a href=\"Private\\Plan für Anna.md\">@</a>",
    "<a href=\" \tPrivate/Plan für Anna.md\n \">@</a>",
    "<a\thref\t=\t\"Private/Plan für Anna.md\">@</a>",
    "<a href=\"x\" href=\"Private/Plan für Anna.md\">@</a>",
    "<a href=\"Private/Plan für Anna.md\" href=\"Private/Plan für Anna.md\">@</a>",
    "<a\nhref=\"Private/Plan für Anna.md\"\ntitle=\"t\">@</a>",
    "<a href=\"file:///home/anna/Private/Plan für Anna.md\">@</a>",
    "<a href=\"/home/anna/vault/Private/Plan für Anna.md\">@</a>",
    "<a href=\"C:\\Users\\anna\\Private\\Plan für Anna.md\">@</a>",
    "<a href=\"\\\\server\\share\\Private\\Plan für Anna.md\">@</a>",
    "<a href=\"//Private/Plan für Anna.md\">@</a>",
    "<a href=\"javascript:alert(1)\">@</a>",
    "<a href=\"&#106;avascript:alert('Private/Plan für Anna.md')\">@</a>",
    "<video src=\"Private/photo of Anna.png\" poster=\"Private/photo of Anna.png\">@</video>",
    "<object data=\"Private/photo of Anna.png\">@</object>",
    "<form action=\"Private/Plan für Anna.md\"><button formaction=\"Private/Plan für Anna.md\">@</button></form>",
    "<picture><source srcset=\"Private/photo of Anna.png 1x, Private/photo of Anna.png 2x\">@</picture>",
    "<meta http-equiv=\"refresh\" content=\"0; url=Private/Plan für Anna.md\">@",
    "<div style=\"background: url(Private/photo of Anna.png); color: red\">@</div>",
    "<iframe srcdoc=\"<a href='Private/Plan für Anna.md'>x</a>\">@</iframe>",
    "<span title=\"Private/Plan für Anna.md\" data-x=\"Private/photo of Anna.png\" aria-label=\"Private/Plan für Anna.md\">@</span>",
    "<a ping=\"Private/Plan für Anna.md https://example.org/p\">@</a>",
    "<svg><a xlink:href=\"Private/Plan für Anna.md\"><text>@</text></a></svg>",
    "<a href=\"Private/Plan für Anna.md#Heading\">@</a>",
    "<a href=\"Private/Plan für Anna.md?x=1\">@</a>",
    "<a href=\"[[Private/Plan für Anna]]\">@</a>",
    "<a href=\"Private/Plan für Anna\">@</a>",
    "<base href=\"Private/Plan für Anna.md\">@",
    "<a href=\"Private/Plan für Anna.md\" onclick=\"x\">@</a>",
    "<a\nhref=\"Private/Plan für Anna.md\">@</a>",
    "<a\nhref=\"Private/Plan für Anna.md\" title=\"Private/Plan für Anna.md\"\nid=\"i\">@</a>",
    "<a href=\"///home/anna/x.md\">@</a>",
    "<a href=\"Private/\nPlan für\nAnna.md\">@</a>",
    "<a title=\"file:///home/anna/x.md\">@</a>",
    "<svg><rect fill=\"url(Private/photo of Anna.svg#g)\"/><text>@</text></svg>",
];

/// The tags that CommonMark reads as a tag only in an HTML block (no blank between attributes, a `/` for the blank, an end tag with attributes); in a paragraph they are text.
const BLOCK_TAGS: &[&str] =
    &["<a href=\"Private/Plan für Anna.md\"title=\"t\">@</a>", "<a/href=\"Private/Plan für Anna.md\">@</a>", "<a/class=\"c\"/href='Private/Plan für Anna.md'/title=t>@</a>", "<b>@</b href=\"Private/Plan für Anna.md\">"];

/// What Markdown reads where an address is not in a tag: a link reference definition and a link in angle brackets (with no blank in it).
const MARKDOWN: &[&str] = &[
    "[@][r44]\n\n[r44]: <Private/Plan für Anna.md> \"Private/Plan für Anna.md\"",
    "<file:///home/anna/Private/Plan%20f%C3%BCr%20Anna.md> @",
    "- [@][r45]\n\n  [r45]:\n  Private/Plan%20für%20Anna.md",
    "> [@][r46]\n>\n> [r46]: Private/Plan%20für%20Anna.md",
];

/// `text` with `first` in front of its first line and `rest` in front of the others.
fn prefixed(text: &str, first: &str, rest: &str) -> String {
    text.lines().enumerate().map(|(i, l)| format!("{}{l}", if i == 0 { first } else { rest })).collect::<Vec<_>>().join("\n")
}

/// The note with every form, each with its own word, in a block of its own: a tag in a paragraph, in an HTML block, in a quote and in a list item.
pub(super) fn all_forms() -> (String, Vec<String>) {
    let mut blocks: Vec<String> = Vec::new();
    for tag in TAGS {
        blocks.extend([tag.to_string(), prefixed(tag, "> ", "> "), prefixed(tag, "- ", "  ")]);
    }
    for tag in TAGS.iter().chain(BLOCK_TAGS) {
        let inside = format!("<div>\n{tag}\n</div>");
        blocks.extend([prefixed(&inside, "> ", "> "), prefixed(&inside, "- ", "  "), inside]);
    }
    blocks.extend(MARKDOWN.iter().map(|m| m.to_string()));
    let words: Vec<String> = (0..blocks.len()).map(|i| format!("word{i}end")).collect();
    let note = blocks.iter().zip(&words).map(|(block, word)| block.replace('@', word)).collect::<Vec<_>>().join("\n\n");
    (format!("{note}\n"), words)
}

// spec: SITE-107
#[test]
fn site_107_an_address_of_a_note_or_picture_that_is_not_published_is_out_of_the_tag_in_every_form_and_the_words_stay() {
    let (note, words) = all_forms();
    let e = vault("s105a", &note, &[]).export();
    let b = body(&page(&e, "n.md"));
    for word in &words {
        assert!(b.contains(word.as_str()), "{word} is not on the page:\n{b}");
    }
    let site = site_text(&e);
    for never in NEVER {
        assert!(!site.contains(never), "{never} is in the site:\n{b}");
    }
    assert!(urls(&b).is_empty(), "no address of the site was made of a path that is not published: {b}");
    assert!(b.contains("[r44]: <>"), "a definition with no address: {b}");
    let said = held(&e);
    assert!(!said.is_empty());
    for w in &said {
        assert!(w.starts_with("N.md: "), "{w}");
        for never in NEVER {
            assert!(!w.contains(never), "{never} is in a warning: {w}");
        }
        assert!(!site.contains(w.as_str()), "a warning is not in the site: {w}");
    }
}

// spec: SITE-107
#[test]
fn site_107_what_is_left_of_a_tag_is_the_tag_without_the_attribute_and_it_is_still_a_tag() {
    let note = "<div>\n<a href=\"Private/Plan für Anna.md\"title=\"t\">w0</a>\n<a/href=\"Private/Plan für Anna.md\">w1</a>\n<a href=\"x\" href=\"Private/Plan für Anna.md\">w2</a>\n\
        <a href=\"Private/Plan für Anna.md\" href=\"Private/Plan für Anna.md\">w3</a>\n<a\nhref=\"Private/Plan für Anna.md\"\ntitle=\"t\">w4</a>\n\
        <video src=\"Private/photo of Anna.png\" poster=\"Private/photo of Anna.png\">w5</video>\n<object data=\"Private/photo of Anna.png\">w6</object>\n\
        <span title=\"Private/Plan für Anna.md\" data-x=\"Private/photo of Anna.png\" aria-label=\"Private/Plan für Anna.md\">w7</span>\n\
        <a ping=\"Private/Plan für Anna.md https://example.org/p\">w8</a>\n<iframe srcdoc=\"<a href='Private/Plan für Anna.md'>x</a>\">w9</iframe>\n\
        <div style=\"background: url(Private/photo of Anna.png); color: red\">w10</div>\n<a\thref\t=\t\"Private/Plan für Anna.md\">w11</a>\n</div>\n\n\
        > <a\n> href=\"Private/Plan für Anna.md\"\n> title=\"t\">w12</a>\n\n- <a\n  href=\"Private/Plan für Anna.md\"\n  title=\"t\">w13</a>\n";
    let e = vault("s105i", note, &[]).export();
    let b = body(&page(&e, "n.md"));
    let want = "<div>\n<a title=\"t\">w0</a>\n<a/>w1</a>\n<a>w2</a>\n<a>w3</a>\n<a\ndata-x\ntitle=\"t\">w4</a>\n<video>w5</video>\n<object>w6</object>\n<span>w7</span>\n\
        <a ping=\"https://example.org/p\">w8</a>\n<iframe>w9</iframe>\n<div>w10</div>\n<a>w11</a>\n</div>\n\n> <a\n> data-x\n> title=\"t\">w12</a>\n\n- <a\n  data-x\n  title=\"t\">w13</a>\n";
    assert_eq!(b, want);
    assert!(held(&e).len() >= 4 && e.warnings.iter().any(|w| w.contains(" more addresses that are not published or not web addresses are left out")), "five of them are named, the rest is counted: {:?}", e.warnings);
}

// spec: SITE-107
#[test]
fn site_107_an_address_of_a_published_note_or_file_is_the_address_of_the_site_and_a_web_address_stays() {
    let note = "<a href=\"Other.md\">w0</a> and <a href=\"Other.md#Head\">w1</a> <a href=\"pic.png\">w2</a> <a href=Other>w3</a> <a href=\"Other%2Emd\">w4</a>\n\n\
        <picture><source srcset=\"pic.png 1x, Other.md 2x, https://example.org/p.png 3x\">w5</picture>\n\n\
        <a href=\"https://example.org/a?x=1&amp;y=2\" ping=\"Other.md\">w6</a> <a href=\"mailto:a@b.c\">w7</a> <a href=\"#top\">w8</a> <a href=\"tel:+49\">w9</a> <a href=\"//example.org/x\">w10</a>\n\n\
        <meta http-equiv=refresh content=\"5; url=Other.md\">w11\n\n[w12][r]\n\n[r]: Other.md#Head \"A title\"\n\n<https://example.org/auto> w13\n";
    let e = vault("s105b", note, &[]).export();
    let b = body(&page(&e, "n.md"));
    assert_eq!(urls(&b), ["/other/", "/other/#head", "/media/files/pic.png", "/other/", "/other/", "/media/files/pic.png", "/other/", "/other/", "/other/"], "{b}");
    for kept in [
        "<a href=\"{{< shale-url \"",
        "<source srcset=\"{{< shale-url \"",
        "\" >}} 1x, {{< shale-url \"",
        "\" >}} 2x, https://example.org/p.png 3x\">",
        "<a href=\"https://example.org/a?x=1&amp;y=2\" ping=\"{{< shale-url \"",
        "<a href=\"mailto:a@b.c\">",
        "<a href=\"#top\">",
        "<a href=\"tel:+49\">",
        "<a href=\"//example.org/x\">",
        "<meta http-equiv=refresh content=\"5; url={{< shale-url \"",
        "[r]: </other/#head>",
        "<https://example.org/auto> w13",
    ] {
        assert!(b.contains(kept), "{kept} is missing:\n{b}");
    }
    assert!(has(&e, "static/media/files/pic.png"), "the picture that a tag names is copied to the site");
    assert!(held(&e).is_empty(), "{:?}", e.warnings);
}

// spec: SITE-107
#[test]
fn site_107_a_picture_tag_that_markdown_does_not_read_gets_the_address_of_the_site_or_none() {
    let note = "<img src=pic.png alt=Sea> and <img src=Private/photo%20of%20Anna.png alt=Someone> and <img srcset=\"Private/photo of Anna.png 2x\" src=\"pic.png\" alt=\"x\">\n";
    let e = vault("s105c", note, &[]).export();
    let b = body(&page(&e, "n.md"));
    assert!(b.starts_with("<img src=\"{{< shale-url \""), "{b}");
    assert!(b.contains("\" >}}\" alt=Sea> and <img alt=Someone> and ![x](/media/files/pic.png"), "{b}");
    let site = site_text(&e);
    for never in NEVER {
        assert!(!site.contains(never), "{never} is in the site:\n{b}");
    }
}

// spec: SITE-107
#[test]
fn site_107_the_summary_names_the_note_the_tag_and_the_line_and_never_the_address_and_counts_the_rest() {
    let one = "<a href=\"Private/Plan für Anna.md\">w</a>\n\n";
    let e = vault("s105d", &format!("Intro\n\n{one}{one}"), &[]).export();
    let said = held(&e);
    assert_eq!(said.len(), 2, "{:?}", e.warnings);
    assert!(said[0].starts_with("N.md: <a> in line 3: the address in href is not published, is missing or is not a web address; it is left out of the page and the words stay"), "{}", said[0]);
    assert!(said[1].contains("in line 5"), "{}", said[1]);
    for w in &said {
        assert!(NEVER.iter().all(|n| !w.contains(n)), "no word of the address: {w}");
    }
    let e = vault("s105e", &one.repeat(8), &[]).export();
    assert_eq!(held(&e).len(), 5, "five are named: {:?}", e.warnings);
    assert_eq!(e.warnings.iter().filter(|w| w.contains("3 more addresses that are not published or not web addresses are left out")).count(), 1, "{:?}", e.warnings);
}

// spec: SITE-107
#[test]
fn site_107_nothing_of_a_note_that_is_not_published_is_in_any_place_of_a_page_a_tag_can_stand_in() {
    let tag = |word: &str| format!("<a href=Private/Plan%20f%C3%BCr%20Anna.md>{word}</a>");
    let note = format!(
        "---\nsummary: {}\ndescription: x {}\ncustom: {}\ntitle: T {}\n---\n# Top {}\n\n## Head {}\n\n> [!note] Title {}\n> body {}\n\n| {} | d |\n|---|---|\n| e | f |\n\n- [ ] task {}\n\ntext[^1]\n\n[^1]: note {}\n\n![[Embedded]]\n\n<details>\n<summary>{}</summary>\n\nin {}\n\n</details>\n",
        tag("fsum"),
        tag("fdesc"),
        tag("fcus"),
        tag("ftitle"),
        tag("h1"),
        tag("h2"),
        tag("ctitle"),
        tag("cbody"),
        tag("cell"),
        tag("task"),
        tag("fn"),
        tag("dsum"),
        tag("dbody")
    );
    let embedded = format!("emb {}\n", tag("embw"));
    let e = vault("s105f", &note, &[("Embedded.md", embedded.as_str())]).export();
    let full = page(&e, "n.md");
    for word in ["fsum", "fdesc", "fcus", "ftitle", "h1", "h2", "ctitle", "cbody", "cell", "task", "fn", "dsum", "dbody", "embw"] {
        assert!(full.contains(word), "{word} is not on the page:\n{full}");
    }
    // where a tag is shown as characters (a property, the title of a callout), its end tag goes with it
    assert!(full.contains("\"summary\": \"fsum\"") && full.contains(">Title ctitle</div>"), "{full}");
    let site = site_text(&e);
    for never in NEVER {
        assert!(!site.contains(never), "{never} is in the site:\n{full}");
    }
}

// spec: SITE-107
#[test]
fn site_107_an_alt_text_or_a_style_or_a_title_that_is_a_path_goes_and_one_with_more_than_a_path_stays() {
    let note = "![[pic.png|Private/Plan für Anna.md]] and ![[pic.png|a picture]] and <span title=\"see Private/Plan für Anna.md there\" style=\"color: red\">kept</span> and <span title=\"Other.md\">pub</span>\n";
    let e = vault("s105g", note, &[]).export();
    let b = body(&page(&e, "n.md"));
    assert!(b.contains("![](/media/files/pic.png") && b.contains("![a picture](/media/files/pic.png"), "{b}");
    assert!(b.contains("<span title=\"see Private/Plan für Anna.md there\" style=\"color: red\">kept</span>"), "a path in the middle of a sentence stays, the limit that the guide names: {b}");
    assert!(b.contains("<span title=\"Other.md\">pub</span>"), "the path of a note that is published is free text: {b}");
    assert!(!b.contains("Private/Plan für Anna.md]]") && b.matches("Private/Plan für Anna.md").count() == 1, "{b}");
}

// spec: SITE-107
#[test]
fn site_107_a_title_with_a_tag_with_an_address_is_its_words() {
    let e = vault("s105h", "---\ntitle: A <a href=\"Private/Plan für Anna.md\">plan</a>\n---\nText [[Other]]\n", &[]).export();
    let site = site_text(&e);
    assert!(site.contains("A plan"), "{site}");
    for never in NEVER {
        assert!(!site.contains(never), "{never} is in the site");
    }
}

// spec: SITE-107
#[test]
fn site_107_no_line_of_a_tag_is_left_empty_or_with_the_end_of_the_tag_in_front() {
    let note = "<a\nhref=\"Private/Plan für Anna.md\">w0</a>\n\n<a href=\"Private/\nPlan für\nAnna.md\">w1</a>\n\n<a\nhref=\"Private/Plan für Anna.md\" title=\"Private/Plan für Anna.md\"\nid=\"i\">w2</a>\n\n\
        <div>\n<b>w3</b href=\"Private/Plan für Anna.md\">\n</div>\n\n- [w4][r]\n\n  [r]:\n  Private/Plan%20für%20Anna.md \"t\"\n";
    let e = vault("s105j", note, &[]).export();
    let want = "<a\ndata-x>w0</a>\n\n<a\ndata-x\ndata-x>w1</a>\n\n<a\ndata-x\nid=\"i\">w2</a>\n\n<div>\n<b>w3</b>\n</div>\n\n- [w4][r]\n\n  [r]: <>\n";
    assert_eq!(body(&page(&e, "n.md")), want);
    assert!(e.warnings.iter().any(|w| w.contains("an end tag")), "{:?}", e.warnings);
}
