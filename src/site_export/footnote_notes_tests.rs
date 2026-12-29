//! The footnote definitions the website loses (EDIT-319).

use super::test_support::Fixture;

// spec: EDIT-319
#[test]
fn edit_319_the_website_names_a_definition_nothing_uses_and_one_that_only_an_html_block_uses() {
    let note = "a[^1]\n\n[^1]: used\n\n[^9]: SECRETWORDS\n\n<div>\nin html[^2]\n</div>\n\nblank[^3]\n\n<div>\n\nin a div after a blank line[^4]\n\n</div>\n\n[^2]: only in html\n\n[^3]: used\n\n[^4]: used too\n";
    let f = Fixture::with("s319", "\"all_notes\": true", &[("Plan.md", note)]);
    let e = f.export();
    assert_eq!(e.warnings.iter().filter(|w| w.contains("footnote “9” (line 5) is not used and is left out")).count(), 1, "{:?}", e.warnings);
    assert_eq!(e.warnings.iter().filter(|w| w.contains("“Plan.md”: footnote “2” (line 19) is only used inside an HTML block")).count(), 1, "{:?}", e.warnings);
    assert!(e.warnings.iter().all(|w| !w.contains("SECRETWORDS") && !w.contains("“3”") && !w.contains("“4”")), "{:?}", e.warnings);
}
