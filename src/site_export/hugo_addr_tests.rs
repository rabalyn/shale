//! Real builds of the pages of notes with addresses in raw HTML (SITE-107, #1497): the address of a published note or file in a tag is the address of the site
//! also when the site is served below a path, and nothing of a note or picture that is not published, nor of this computer, is in any file Hugo writes, the feed
//! included. Hugo is an external program (BUILD-018): a test skips with a printed note when it is missing.

use super::cli::{export, Args};
use super::html_addr_export_tests::{all_forms, vault_in};
use super::hugo_tests::{all_files, build, html, hugo_here};
use super::page_view_tests::from_content;
use super::test_support::Fixture;
use std::path::PathBuf;

/// What no file of a built site may hold: the strings of the forms of the private note and picture, as Hugo may write them, and the path of this computer. (Words
/// like "private" are left out: the theme has words of its own.)
const NEVER_BUILT: &[&str] = &["Private/", "Private%2F", "Plan f", "Plan%20f", "Anna.", "photo of", "photo%20of", "%C3%BCr", "für", "/home/anna", "Users\\anna"];

/// Export `f` and build it with `hugo` and these more arguments into `public-more`, and the folder.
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

/// That no page, feed or data file of the folder `dir`, and no name of a file in it, holds any of `NEVER_BUILT` or the folder of the vault.
fn assert_nothing_private(dir: &std::path::Path, vault: &std::path::Path) {
    let mut files = Vec::new();
    all_files(dir, &mut files);
    assert!(!files.is_empty());
    let root = vault.to_string_lossy().into_owned();
    for file in files {
        let name = file.strip_prefix(dir).unwrap().to_string_lossy().into_owned();
        for never in NEVER_BUILT.iter().copied().chain([root.as_str()]) {
            assert!(!name.contains(never), "{never} is in the name {name}");
        }
        if matches!(file.extension().and_then(|e| e.to_str()), Some("html" | "xml" | "json" | "txt")) {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            for never in NEVER_BUILT.iter().copied().chain([root.as_str()]) {
                assert!(!text.contains(never), "{never} is in {name}:\n{text}");
            }
        }
    }
}

// spec: SITE-107
#[test]
fn site_107_the_address_of_a_published_note_or_file_in_a_tag_is_the_address_of_the_site_also_below_a_path() {
    if !hugo_here() {
        return;
    }
    let note = "<a href=\"Other.md\">pubA</a> <a href=\"Other.md#Head\">pubB</a> <a href=\"pic.png\">pubC</a> <a href=\"https://example.org/x\" ping=\"Other.md\">pubF</a>\n\n\
        <picture><source srcset=\"pic.png 1x, Other.md 2x, https://example.org/p.png 3x\">pubD</picture>\n\n\
        <meta http-equiv=refresh content=\"5; url=Other.md\">\n\n[pubE][r]\n\n[r]: Other.md#Head\n";
    for (tag, rules, base) in [("h105a", "\"all_notes\": true", ""), ("h105b", "\"all_notes\": true, \"site_address\": \"https://host.example/wiki\"", "/wiki")] {
        let f = vault_in(tag, rules, note, &[]);
        let (public, _) = build(&f);
        let page = html(&public, "n");
        let content = from_content(&page);
        let want = |s: String| assert!(content.contains(&s), "{s} is missing: {content}");
        want(format!("<a href=\"{base}/other/\">pubA</a> <a href=\"{base}/other/#head\">pubB</a> <a href=\"{base}/media/files/pic.png\">pubC</a>"));
        want(format!("<a href=\"https://example.org/x\" ping=\"{base}/other/\">pubF</a>"));
        want(format!("<source srcset=\"{base}/media/files/pic.png 1x, {base}/other/ 2x, https://example.org/p.png 3x\">pubD"));
        want(format!("content=\"5; url={base}/other/\""));
        want(format!("<a href=\"{base}/other/#head\">pubE</a>"));
        assert!(public.join("media/files/pic.png").is_file());
        if !base.is_empty() {
            // minified, and the feed (the theme switches it off) holds the addresses of the site too
            let min = built_with(&f, &["--minify"]);
            let small = std::fs::read_to_string(min.join("n/index.html")).unwrap();
            assert!(small.contains("href=/wiki/other/>pubA</a>") && small.contains("srcset=\"/wiki/media/files/pic.png 1x, /wiki/other/ 2x,"), "{small}");
        }
    }
}

// spec: SITE-107
#[test]
fn site_107_nothing_of_a_note_or_picture_that_is_not_published_or_of_this_computer_is_in_a_built_site_or_its_feed() {
    if !hugo_here() {
        return;
    }
    let (note, words) = all_forms();
    let f = vault_in("h105c", "\"all_notes\": true, \"site_address\": \"https://host.example/wiki\"", &note, &[("Back.md", "[[N]]\n")]);
    let (public, _) = build(&f);
    let page = html(&public, "n");
    for word in &words {
        assert!(page.contains(word.as_str()), "{word} is not on the page:\n{}", from_content(&page));
    }
    assert_nothing_private(&public, &f.dir);
    // the same with the feed on, which holds the content of every page
    let config = std::fs::read_to_string(f.out().join("hugo.toml")).unwrap();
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
    assert!(f.root.join("public-feed/index.xml").is_file());
    assert_nothing_private(&f.root.join("public-feed"), &f.dir);
}
