//! The tests of what a pick does (DMS-037, DMS-039, DMS-040, DMS-042).

use super::*;

// spec: DMS-039
#[test]
fn dms_039_the_front_matter_key_beats_the_vault_default_and_alt_shift_l_takes_the_other_one() {
    let plain = "# A note\n";
    let link = "---\npaperless: link\n---\nbody\n";
    let download = "---\ntitle: x\npaperless: \"Download\"\n---\nbody\n";
    assert_eq!(effective(plain, Pick::Link, false), Pick::Link, "the vault's default");
    assert_eq!(effective(plain, Pick::Download, false), Pick::Download);
    assert_eq!(effective(link, Pick::Download, false), Pick::Link, "the note's key beats the default");
    assert_eq!(effective(download, Pick::Link, false), Pick::Download);
    // Alt+Shift+L: the other one of the two, whatever decided
    assert_eq!(effective(plain, Pick::Link, true), Pick::Download);
    assert_eq!(effective(link, Pick::Download, true), Pick::Download, "the note says link, so the other is download");
    assert_eq!(effective(download, Pick::Download, true), Pick::Link);
    // what is no key of the front matter is none: the body, a closed block, an unknown value
    assert_eq!(front_matter_pick("text\npaperless: download\n"), None, "no front matter");
    assert_eq!(front_matter_pick("---\ntitle: x\n---\npaperless: download\n"), None, "after the block");
    assert_eq!(front_matter_pick("---\npaperless: maybe\n---\n"), None);
    assert_eq!(front_matter_pick("---\r\npaperless: download\r\n---\r\n"), Some(Pick::Download), "Windows line ends");
}

// spec: DMS-037, DMS-040
#[test]
fn dms_037_the_link_is_a_plain_markdown_link_to_the_details_page_with_a_clean_label() {
    assert_eq!(link("https://p.example/", 12, "Rechnung März"), "[Rechnung März](https://p.example/documents/12/details)");
    assert_eq!(link("https://p.example", 3, "A [wiki]\nlink ]] [[x"), "[A wiki link x](https://p.example/documents/3/details)", "brackets and line breaks of the title do not end the label");
    assert_eq!(link("https://p.example", 3, "  \n "), "[Document 3](https://p.example/documents/3/details)");
    assert_eq!(document_url("https://p.example///", 7), "https://p.example/documents/7/details");
}

// spec: DMS-040, DMS-042
#[test]
fn dms_040_the_file_link_takes_the_place_of_the_placeholder_and_the_source_stays_next_to_it() {
    let placeholder = link("https://p.example", 12, "Rechnung");
    let file = crate::media::link_for(std::path::Path::new("z_media/2026/12/261202_Rechnung.pdf"));
    assert_eq!(file, "[[z_media/2026/12/261202_Rechnung.pdf]]");
    let done = arrived(&file, "https://p.example", 12, "Rechnung");
    assert_eq!(done, "[[z_media/2026/12/261202_Rechnung.pdf]] ([Rechnung in Paperless](https://p.example/documents/12/details))");
    let note = format!("Siehe {placeholder} und mehr.");
    assert_eq!(note.replacen(&placeholder, &done, 1), format!("Siehe {done} und mehr."));
    assert!(!done.contains(&placeholder), "the placeholder is gone: the source link has its own label");
}

// spec: DMS-040
#[test]
fn dms_040_the_placeholder_is_the_text_the_completion_writes_for_a_pick() {
    use crate::dms::completion::{pick_text, Row};
    for (id, title) in [(1, "Rechnung März 2026"), (7, "Plan [v2]\n[draft]"), (8, "[]"), (9, "  A   b  "), (10, "x ]] y [[ z")] {
        let written = pick_text(&Row { id, title: crate::remote_text::plain_name(title), detail: String::new() }, "https://p.example");
        assert_eq!(link("https://p.example", id, &crate::remote_text::plain_name(title)), written, "{title:?}: the download finds its placeholder by this text");
    }
}
