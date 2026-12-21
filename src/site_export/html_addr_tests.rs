//! The reading of the addresses in raw HTML (SITE-107, #1497): what an address is from its characters, the attributes of a tag, the lines of a tag in a quote or a
//! list item, the title and the properties of a note, and the one list of the attributes that hold an address. What an export makes of them is in
//! `html_addr_export_tests.rs`.

use super::html_addr::without_address_tags;
use crate::markdown::html_attrs::{parse_attrs, tag_name, ADDRESS_ATTRS};
use crate::markdown::html_raw::analyse;
use crate::markdown::html_url::{decode_entities, kind, places, refresh, srcset, style_is_safe, unescape, Kind};

fn plain(a: &str) -> bool {
    kind(a) == Kind::Plain
}

fn path(a: &str) -> bool {
    matches!(kind(a), Kind::Path(_))
}

fn other(a: &str) -> bool {
    kind(a) == Kind::Other
}

// spec: SITE-107
#[test]
fn site_107_a_web_mail_or_phone_address_or_a_place_on_the_page_is_written_as_typed_in_every_form_a_browser_reads_it() {
    for a in [
        "https://example.org/a?b=1&c=2",
        "HTTP://EXAMPLE.ORG",
        "mailto:a@b.c",
        "tel:+4930123",
        "#top",
        "#Private/Plan",
        "",
        "   ",
        "&#104;ttps://example.org",
        "&#x68;ttps://example.org/",
        "&#104ttps://example.org",
        "htt&Tab;ps://example.org",
        "https&colon;//example.org",
        "\thttps://example.org",
        " \u{1}https://example.org",
        "ht\ntps://example.org",
        "https:\\\\example.org\\x",
    ] {
        assert!(plain(a), "{a:?} is a web address: {:?}", kind(a));
    }
    assert!(matches!(kind("//example.org/x"), Kind::WebOrPath(_)), "a web address of the same scheme, unless the vault has that path");
}

// spec: SITE-107
#[test]
fn site_107_every_other_scheme_and_every_path_of_this_computer_is_held_back() {
    for a in [
        "file:///home/anna/Private/Plan.md",
        "FILE:///x",
        "javascript:alert(1)",
        "&#106;avascript:alert(1)",
        "jav&#x09;ascript:alert(1)",
        "data:text/html,x",
        "C:\\Users\\anna\\x.md",
        "c:/x",
        "\\\\server\\share\\x.md",
        "//host\\x",
        "http:Private/Plan.md",
        "https:",
        "https:///x",
        "ftp://example.org/x",
        "sms:123",
        "&Pcy;rivate/Plan.md",
    ] {
        assert!(other(a), "{a:?} is held back: {:?}", kind(a));
    }
}

// spec: SITE-107
#[test]
fn site_107_what_may_be_a_path_of_the_vault_is_looked_for_in_the_vault_after_it_is_read_as_a_browser_reads_it() {
    for a in [
        "Private/Plan.md",
        "Private/Plan for Anna.md",
        "../Private/Plan.md",
        "./x.png",
        "a%2fb.md",
        "/home/anna/x.md",
        "?x=1",
        "Plan.md",
        "Private\\Plan.md",
        "Private&sol;Plan.md",
        "Private&#47;Plan.md",
        "Private&#47Plan.md",
        "%50rivate/Plan.md",
        "Public/../Private/Plan.md",
        // (a browser decodes once: the `&colon;` that is left is no `:`, so it is no scheme)
        "javascript&amp;colon;x",
    ] {
        assert!(path(a), "{a:?} may be a path: {:?}", kind(a));
    }
    let Kind::Path(p) = kind("Private&#47;Plan%20f%C3%BCr&#32;Anna.md#Head%20x") else { panic!("a path") };
    assert_eq!(p[0].target, "Private/Plan%20f%C3%BCr Anna", "as typed, with the references decoded");
    assert!(p.iter().any(|p| p.target == "Private/Plan für Anna" && p.heading.as_deref() == Some("Head x")), "{p:?}");
    let Kind::Path(p) = kind("Private%252FPlan.md") else { panic!("a path") };
    assert!(p.iter().any(|p| p.target == "Private/Plan"), "a double encoding is undone: {p:?}");
    assert!(places("#x").is_empty(), "no target, no place");
    assert_eq!(unescape("%zz%2"), "%zz%2");
    assert_eq!(unescape("%41%2"), "A%2");
    assert_eq!(unescape("%+1"), "%+1", "a sign is no digit");
}

// spec: SITE-107
#[test]
fn site_107_character_references_are_decoded_as_a_browser_decodes_them_in_an_attribute() {
    for (typed, decoded) in [
        ("a&amp;b", Some("a&b")),
        ("&lt;&gt;&quot;&apos;", Some("<>\"'")),
        ("&#65;&#x42;&#X43;", Some("ABC")),
        ("&#0;", Some("\u{fffd}")),
        ("&#1114112;", Some("\u{fffd}")),
        ("&#9999999999;", Some("\u{fffd}")),
        ("&amp", Some("&")),
        ("&ampx", Some("&ampx")),
        ("&amp=1", Some("&amp=1")),
        ("a & b", Some("a & b")),
        ("&;", Some("&;")),
        ("&#;", Some("&#;")),
        ("&#x;", Some("&#x;")),
        ("&", Some("&")),
        ("&#", Some("&#")),
        ("&nosuch;", None),
        ("a&Pcy;b", None),
    ] {
        assert_eq!(decode_entities(typed).as_deref(), decoded, "{typed:?}");
    }
}

// spec: SITE-107
#[test]
fn site_107_a_srcset_is_read_candidate_by_candidate_as_the_standard_reads_it() {
    let pairs = srcset;
    let one = |a: &str, d: &str| (a.to_string(), d.to_string());
    assert_eq!(pairs("a.png 1x, b.png 2x"), [one("a.png", "1x"), one("b.png", "2x")]);
    assert_eq!(pairs("a.png, b.png 2x"), [one("a.png", ""), one("b.png", "2x")]);
    assert_eq!(pairs("x,y.png 100w"), [one("x,y.png", "100w")], "an address may hold a comma");
    assert_eq!(pairs("a.png 1x,b.png 2x"), [one("a.png", "1x"), one("b.png", "2x")]);
    assert_eq!(pairs("a.png evil\""), [one("a.png", "")], "a descriptor that is no size is none");
    assert!(pairs("").is_empty() && pairs("  ,  ").is_empty());
}

// spec: SITE-107
#[test]
fn site_107_the_address_of_a_refresh_is_found_with_or_without_url() {
    assert_eq!(refresh("5"), None);
    assert_eq!(refresh("0; url=Private/x.md"), Some(("0".to_string(), "Private/x.md".to_string())));
    assert_eq!(refresh("3;URL='x.md'"), Some(("3".to_string(), "x.md".to_string())));
    assert_eq!(refresh("0 x.md"), Some(("0".to_string(), "x.md".to_string())));
    assert_eq!(refresh("1.5, url = \"x.md\""), Some(("1.5".to_string(), "x.md".to_string())));
}

// spec: SITE-107
#[test]
fn site_107_a_style_stays_when_it_loads_nothing_that_is_not_a_web_address() {
    for safe in [
        "color: red",
        "color: #F00; background: #FF0",
        "background: url(https://example.org/a.png)",
        "background:url('//cdn.example/a.png')",
        "background: url(#grad)",
        "background: image-set(\"https://x/a.png\" 1x, \"https://x/b.png\" 2x)",
        "float: left; margin: 0 4px",
    ] {
        assert!(style_is_safe(safe), "{safe}");
    }
    for unsafe_ in [
        "background: url(Private/photo.png)",
        "background:url( 'a.png' )",
        "background: image-set(\"a.png\" 1x)",
        "@import 'a.css'",
        "background: u\\72l(a.png)",
        "background: src(\"a.png\")",
        "background: url(data:image/png;base64,AAAA)",
        "background: url()",
        "background: URL(a.png)",
        "list-style: url(a.png), url(https://x/y.png)",
        "background: url(///x)",
    ] {
        assert!(!style_is_safe(unsafe_), "{unsafe_}");
    }
}

fn attrs(tag: &str) -> Vec<(String, Option<String>)> {
    parse_attrs(tag).into_iter().map(|a| (tag[a.name.clone()].to_string(), a.value.map(|v| tag[v].to_string()))).collect()
}

fn pair(n: &str, v: Option<&str>) -> (String, Option<String>) {
    (n.to_string(), v.map(str::to_string))
}

// spec: SITE-107
#[test]
fn site_107_the_attributes_of_a_tag_are_cut_as_the_tokenizer_of_html_cuts_them() {
    assert_eq!(attrs("<a href=\"x\" title='y' data-a=b disabled>"), [pair("href", Some("x")), pair("title", Some("y")), pair("data-a", Some("b")), pair("disabled", None)]);
    assert_eq!(attrs("<a href=\"x\"title=\"y\">"), [pair("href", Some("x")), pair("title", Some("y"))], "no blank between attributes");
    assert_eq!(attrs("<a/href=x>"), [pair("href", Some("x"))], "a slash between");
    assert_eq!(attrs("<a href=x href=y>"), [pair("href", Some("x")), pair("href", Some("y"))], "the same twice: both are looked at");
    assert_eq!(attrs("<img src = \"a b.png\" >"), [pair("src", Some("a b.png"))]);
    assert_eq!(attrs("<a href=x/>"), [pair("href", Some("x/"))]);
    assert_eq!(attrs("<a\nhref=\"x\"\n>"), [pair("href", Some("x"))]);
    assert_eq!(attrs("<a href=\"x>"), [pair("href", Some("x"))], "a quote that is never closed ends at the `>`");
    assert_eq!(attrs("<a href=>"), [pair("href", Some(""))]);
    assert!(attrs("</a>").is_empty() && attrs("<br/>").is_empty());
    assert_eq!((tag_name("<A HREF=x>"), tag_name("</a>"), tag_name("<br/>"), tag_name("<svg:a>")), ("a".to_string(), String::new(), "br".to_string(), "svg:a".to_string()));
}

/// The text of the places of the bytes `r` of a tag, joined.
fn placed(text: &str, tag: &crate::markdown::html_raw::TagText, r: std::ops::Range<usize>) -> String {
    tag.places(r).iter().map(|p| &text[p.clone()]).collect()
}

// spec: SITE-107
#[test]
fn site_107_a_tag_over_several_lines_in_a_quote_a_list_item_or_a_block_is_read_without_the_marks_in_front_of_its_lines() {
    for (text, value) in [
        ("> <a\n> href=\"Private/x.md\">words</a>\n", "Private/x.md"),
        ("> <a href=\"Private/\n> x.md\">words</a>\n", "Private/\nx.md"),
        ("- item <a\n  href=\"Private/x.md\">words</a>\n", "Private/x.md"),
        ("> <div\n> class=\"a\" title=\"Private/x.md\">\n> x\n", "Private/x.md"),
        ("<div\nclass=\"a\" title=\"Private/x.md\">\nx\n", "Private/x.md"),
    ] {
        let raw = analyse(text, &[]);
        let tag = raw.texts.first().unwrap_or_else(|| panic!("a tag in {text:?}"));
        let attr = parse_attrs(&tag.joined).into_iter().find(|a| a.value.as_ref().is_some_and(|v| tag.joined[v.clone()].contains("x.md"))).unwrap_or_else(|| panic!("an attribute in {:?}", tag.joined));
        let range = attr.value.unwrap();
        assert_eq!(tag.joined[range.clone()], *value, "{text:?}");
        let there = placed(text, tag, range);
        assert_eq!(there, value, "the text at the places of the value, with no mark of a quote in it: {text:?}");
        assert!(!there.contains('>'), "{text:?}");
    }
}

// spec: SITE-107
#[test]
fn site_107_the_tags_of_a_long_text_are_read_once_and_the_work_grows_with_the_text() {
    let one = "<a href=\"Private/x.md\" title=\"t\">w</a>\n\n";
    for n in [2000usize, 4000] {
        let text = one.repeat(n);
        let raw = analyse(&text, &[]);
        assert_eq!(raw.texts.len(), 2 * n, "the opening and the closing tag of each");
        let joined: usize = raw.texts.iter().map(|t| t.joined.len()).sum();
        assert!(joined <= text.len(), "the text of the tags is a part of the text: {joined} of {}", text.len());
        let read: usize = raw.texts.iter().map(|t| parse_attrs(&t.joined).len()).sum();
        assert_eq!(read, 2 * n, "two attributes in each opening tag, each read once");
    }
}

// spec: SITE-107
#[test]
fn site_107_the_one_list_of_the_attributes_that_hold_an_address_is_lower_case_and_has_each_name_once() {
    for name in [
        "href",
        "src",
        "srcset",
        "imagesrcset",
        "poster",
        "data",
        "cite",
        "action",
        "formaction",
        "background",
        "longdesc",
        "xlink:href",
        "ping",
        "manifest",
        "codebase",
        "archive",
        "classid",
        "profile",
        "icon",
        "lowsrc",
        "dynsrc",
        "xml:base",
        "usemap",
    ] {
        assert!(ADDRESS_ATTRS.contains(&name), "{name} is on the list");
    }
    let mut sorted = ADDRESS_ATTRS.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), ADDRESS_ATTRS.len(), "each name once");
    assert!(ADDRESS_ATTRS.iter().all(|n| *n == n.to_ascii_lowercase()));
}

// spec: SITE-107
#[test]
fn site_107_a_title_or_a_property_shows_no_tag_with_an_address_that_is_not_a_web_address() {
    for (typed, shown) in [
        ("The <a href=\"Private/Plan.md\">plan</a> of it", "The plan of it"),
        ("<a href=\"https://example.org/a\">web</a>", "<a href=\"https://example.org/a\">web</a>"),
        ("<span title=\"colour\" style=\"color: red\">red</span>", "<span title=\"colour\" style=\"color: red\">red</span>"),
        ("a <b>bold</b> b < c", "a <b>bold</b> b < c"),
        ("x <img src=Private/p.png> y", "x  y"),
        ("see <file:///home/anna/Plan.md> here", "see  here"),
        ("see <https://example.org> here", "see <https://example.org> here"),
        ("<iframe srcdoc=\"x\">t</iframe>", "t"),
        ("<p style=\"background: url(a.png)\">t</p>", "t"),
        // (an end tag goes only with a start tag that went before it)
        ("a </a> b <a href=\"x.md\">c</a></a>", "a </a> b c</a>"),
    ] {
        assert_eq!(without_address_tags(typed), shown, "{typed}");
    }
}

// spec: SITE-107
#[test]
fn site_107_an_address_without_a_host_of_the_web_is_a_path_and_an_end_tag_shows_its_attributes() {
    for a in ["///home/anna/x.md", "//Private/Plan.md", "//home/anna/x.md", "//./x.md"] {
        assert!(path(a), "{a:?}: {:?}", kind(a));
    }
    assert!(!style_is_safe("background: url(//home/anna/a.png)"));
    assert_eq!(attrs("</a href=\"Private/x.md\">"), [pair("href", Some("Private/x.md"))]);
}

// spec: SITE-107
#[test]
fn site_107_a_link_definition_is_found_where_markdown_reads_one_and_nowhere_else() {
    let text = "[a]: Private/a.md \"t\"\n\n- [b]: Private/b.md\n\n> [c]:\n> Private/c.md\n\n[d\\]d]: <Private/d e.md>\n\n    [code]: Private/f.md\n\n```\n[g]: Private/g.md\n```\n\nwords\n[h]: Private/h.md\n\n[^1]: Private/i.md\n";
    let found = analyse(text, &[]).definitions;
    assert_eq!(found.iter().map(|(_, a)| a.as_str()).collect::<Vec<_>>(), ["Private/a.md", "Private/b.md", "Private/c.md", "Private/d e.md"]);
    assert_eq!(&text[found[0].0.clone()], " Private/a.md \"t\"", "the address and the title, after the `:`");
    assert_eq!(&text[found[3].0.clone()], " <Private/d e.md>", "an escaped `]` does not end the label");
}
