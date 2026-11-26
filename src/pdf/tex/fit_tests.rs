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
    let made = "---\nlatex-template: hs/thesis\ntitle: <T>\nauthor: <A>\n---\n# One\n";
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
