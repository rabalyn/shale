//! What a link of an add-on's diagram may open (EXT-383): a page of the diagram, a web or mail address (for the opener of a note, which checks it again), a name or relative path of the
//! vault, and nothing else.

use super::links::{classify, Link};

// spec: EXT-383
#[test]
fn ext_383_a_link_is_a_page_a_web_or_mail_address_a_name_of_the_vault_or_it_is_refused() {
    assert_eq!(classify("data:page/id,p2"), Link::Page("p2".to_string()));
    assert_eq!(classify("  DATA:PAGE/ID,Seite 2 "), Link::Page("Seite 2".to_string()), "the prefix in any case, the id as written");
    assert_eq!(classify("https://example.org/x?y=1#z"), Link::Url("https://example.org/x?y=1#z".to_string()));
    assert_eq!(classify("mailto:a@example.org?subject=Hi&attach=/etc/passwd"), Link::Url("mailto:a@example.org?subject=Hi".to_string()), "the opener's rules reshape the address");
    assert_eq!(classify("www.example.org"), Link::Url("https://www.example.org".to_string()));
    assert_eq!(classify("Plan"), Link::Note { target: "Plan".to_string(), heading: None });
    assert_eq!(classify("Notes/Plan#Goals"), Link::Note { target: "Notes/Plan".to_string(), heading: Some("Goals".to_string()) });
    assert_eq!(classify("Plan#"), Link::Note { target: "Plan".to_string(), heading: None });
}

// spec: EXT-383, EXT-361
#[test]
fn ext_383_a_scheme_the_opener_does_not_know_a_path_out_of_the_vault_and_hostile_text_are_refused() {
    for bad in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "ftp://example.org/x",
        "data:text/html,<b>x</b>",
        "data:page/id,",
        "https://user:pw@evil.example/",
        "/etc/passwd",
        "\\\\server\\share\\x",
        "C:\\Users\\x",
        "../outside",
        "a/../../outside",
        "..",
        "#only-a-heading",
        "",
        "   ",
        "Plan\u{0}",
        "Plan\nx",
        "https://example.org/ x",
    ] {
        assert!(matches!(classify(bad), Link::Refused(_)), "{bad:?} is refused, not {:?}", classify(bad));
    }
    assert!(matches!(classify(&"a".repeat(3000)), Link::Refused(_)), "a link of thousands of characters");
    assert!(matches!(classify(&format!("data:page/id,{}", "p".repeat(300))), Link::Refused(_)), "a page id of hundreds of characters");
}

// spec: EXT-383
#[test]
fn ext_383_the_reasons_of_a_refused_link_are_the_windows_own_words() {
    use crate::i18n::tr;
    assert_eq!(classify("../x"), Link::Refused(tr("diagram-link-scope")));
    assert_eq!(classify("file:///etc/passwd"), Link::Refused(tr("diagram-link-address")));
    assert_eq!(classify(""), Link::Refused(tr("diagram-link-bad")));
    assert_eq!(classify("data:page/id,"), Link::Refused(tr("diagram-link-page-id")));
}
