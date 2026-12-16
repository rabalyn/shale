//! A folder as one PDF (BOOK, #306): the reading order and the titles (`book`), and the PDF the
//! book is laid out as (`book_export`).

use crate::pdf::book::{self, natural_cmp, Item, Plan};
use crate::pdf::book_export::{export_book, export_book_made, export_folder, Progress};
use crate::pdf::export::tests::{contents, hex, image_sizes, page_ids_and_link_targets, page_streams};
use crate::pdf::export::ExportOptions;
use crate::vault::{rel_to_string, Vault};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// A vault in a temporary folder with these files (a name ending in `/` is an empty folder).
fn vault_with(tag: &str, files: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let dir = test_dir::TestDir::with_name(&format!("book-{tag}"), "vault");
    for (name, text) in files {
        let path = dir.join(name);
        if name.ends_with('/') {
            std::fs::create_dir_all(&path).unwrap();
        } else {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }
    (Vault::open(&dir).unwrap(), dir)
}

/// The reading order as lines: `1 Title`, indented by depth; `- Title` for a note that is left out.
fn outline(plan: &Plan) -> Vec<String> {
    plan.lines().iter().map(|l| format!("{}{}", "  ".repeat(l.depth), l.number.as_ref().map_or(format!("- {}", l.title), |n| format!("{n} {}", l.title)))).collect()
}

/// The handbook of the spec's example, with a note outside it.
const HANDBOOK: &[(&str, &str)] = &[
    ("Handbook/index.md", "---\ntitle: The Handbook\nsubtitle: A book about notes\nauthor: Ada Example\ndate: 2026-11-17\n---\nWelcome to the handbook. Start with [[Getting started]], then [[Writing]].\n"),
    ("Handbook/Getting started.md", "# Getting started\n\nRead [[Tables#Grid|the grid]] first, see [[Outside]] and [[Missing note]], and [site](https://example.com).\n\n## First steps\n\nDo things.\n"),
    ("Handbook/Writing/Writing.md", "---\ntitle: Writing well\n---\nHow to write.\n\n## Part heading\n\ntext\n"),
    ("Handbook/Writing/Lists.md", "## Bullets\n\n- one\n- two\n\n### Nested\n\ntext\n"),
    ("Handbook/Writing/Tables.md", "## Grid\n\ntable text\n"),
    ("Handbook/Appendix.md", "Extra.\n"),
    ("Handbook/Draft.md", "---\nexport: false\n---\nsecret\n"),
    ("Handbook/z_media/pic.png", "not a note"),
    ("Outside.md", "Not in the book.\n"),
];

fn handbook(tag: &str) -> (Vault, test_dir::TestDir) {
    vault_with(tag, HANDBOOK)
}

fn opts() -> ExportOptions {
    ExportOptions::for_note()
}

// spec: BOOK-003
#[test]
fn the_links_of_the_folder_note_give_the_order_then_the_rest_by_name() {
    let (v, _d) = handbook("order-links");
    let plan = book::plan(&v, Path::new("Handbook")).unwrap();
    assert_eq!(outline(&plan), ["1 Getting started", "2 Writing well", "  2.1 Lists", "  2.2 Tables", "3 Appendix", "- Draft"]);
}

// spec: BOOK-003
#[test]
fn order_names_the_notes_and_folders_and_ignores_names_that_are_not_there() {
    let (v, _d) = vault_with(
        "order-prop",
        &[
            ("B/index.md", "---\norder: [Appendix, Writing, Not there, Getting started]\n---\nLinks that do not count: [[Getting started]] [[Appendix]]\n"),
            ("B/Getting started.md", "x\n"),
            ("B/Appendix.md", "x\n"),
            ("B/Writing/a.md", "x\n"),
            ("B/Zebra.md", "x\n"),
            ("C/index.md", "---\norder:\n  - Two\n  - One\n---\n"),
            ("C/One.md", "x\n"),
            ("C/Two.md", "x\n"),
        ],
    );
    assert_eq!(outline(&book::plan(&v, Path::new("B")).unwrap()), ["1 Appendix", "2 Writing", "  2.1 a", "3 Getting started", "4 Zebra"]);
    assert_eq!(outline(&book::plan(&v, Path::new("C")).unwrap()), ["1 Two", "2 One"], "a list on lines too");
}

// spec: BOOK-003
#[test]
fn names_are_compared_naturally_notes_and_folders_mixed_and_a_note_is_printed_once() {
    let (v, _d) = vault_with(
        "natural",
        &[("N/10 Tables.md", "x\n"), ("N/2 Lists.md", "x\n"), ("N/b.md", "x\n"), ("N/A.md", "x\n"), ("N/3 Sub/x.md", "x\n"), ("L/index.md", "[[b]] [[A]] [[b]] [[A#heading]]\n"), ("L/A.md", "x\n"), ("L/b.md", "x\n"), ("L/c.md", "x\n")],
    );
    assert_eq!(outline(&book::plan(&v, Path::new("N")).unwrap()), ["1 2 Lists", "2 3 Sub", "  2.1 x", "3 10 Tables", "4 A", "5 b"]);
    assert_eq!(outline(&book::plan(&v, Path::new("L")).unwrap()), ["1 b", "2 A", "3 c"], "once, at the first place");
    assert_eq!(natural_cmp("2 Lists", "10 Tables"), std::cmp::Ordering::Less);
    assert_eq!(natural_cmp("apple", "Banana"), std::cmp::Ordering::Less, "case does not matter");
    assert_eq!(natural_cmp("x2", "x10"), std::cmp::Ordering::Less);
    assert_eq!(natural_cmp("x002", "x10"), std::cmp::Ordering::Less, "numbers by value");
    assert_eq!(natural_cmp("a", "a1"), std::cmp::Ordering::Less);
    assert_ne!(natural_cmp("a", "A"), std::cmp::Ordering::Equal, "never equal for different names");
}

// spec: BOOK-001
#[test]
fn hidden_and_underscore_folders_and_the_exports_and_templates_of_the_root_are_left_out() {
    let (v, _d) =
        vault_with("reserved", &[("d.md", "x\n"), ("_drafts/b.md", "x\n"), ("exports/old.md", "x\n"), ("Templates/t.md", "x\n"), ("Real/c.md", "x\n"), ("Real/exports/e.md", "x\n"), ("Real/_hidden/h.md", "x\n"), (".git/g.md", "x\n")]);
    let plan = book::plan(&v, Path::new("")).unwrap();
    assert_eq!(outline(&plan), ["1 d", "2 Real", "  2.1 c", "  2.2 exports", "    2.2.1 e"]);
}

// spec: BOOK-001
#[test]
fn folders_without_a_chapter_are_left_out_and_other_files_are_no_chapters() {
    let (v, _d) = vault_with("empty", &[("T/Empty/", ""), ("T/Media/pic.png", "x"), ("T/Drafts/d.md", "---\nexport: false\n---\n"), ("T/Keep/k.md", "x\n"), ("T/sketch.excalidraw", "{}"), ("T/doc.pdf", "x"), ("T/n.md", "x\n")]);
    assert_eq!(outline(&book::plan(&v, Path::new("T")).unwrap()), ["1 Keep", "  1.1 k", "2 n"]);
    assert!(book::plan(&v, Path::new("T/Empty")).unwrap_err().contains("no notes"));
    assert!(book::plan(&v, Path::new("T/Drafts")).unwrap_err().contains("no notes"), "a folder with only left-out notes has no book");
    assert!(book::plan(&v, Path::new("Nothing")).unwrap_err().contains("no folder"));
}

// spec: BOOK-001
#[test]
fn a_note_with_export_false_is_a_chapter_that_is_left_out() {
    let (v, _d) = handbook("left-out");
    let plan = book::plan(&v, Path::new("Handbook")).unwrap();
    let draft = plan.items.iter().find_map(|i| match i {
        Item::Chapter(c) if c.title == "Draft" => Some(c),
        _ => None,
    });
    assert!(draft.is_some_and(|c| c.left_out));
    assert!(!plan.notes().iter().any(|n| n.ends_with("Draft.md")));
}

// spec: BOOK-002
#[test]
fn the_folder_note_is_index_then_readme_then_the_note_named_like_the_folder_then_folder_note_true() {
    let (v, _d) = vault_with(
        "folder-note",
        &[
            ("T/A/Index.md", "x\n"),
            ("T/A/README.md", "x\n"),
            ("T/A/A.md", "x\n"),
            ("T/A/z.md", "x\n"),
            ("T/B/readme.md", "x\n"),
            ("T/B/B.md", "x\n"),
            ("T/C/c.MD", "x\n"),
            ("T/C/other.md", "x\n"),
            ("T/D/a.md", "x\n"),
            ("T/D/chosen.md", "---\nfolder-note: true\n---\n"),
            ("T/E/e1.md", "x\n"),
            ("T/E/e2.md", "x\n"),
            ("T/F/F.md", "---\nfolder-note: true\n---\n"),
            ("T/F/x.md", "---\nfolder-note: true\n---\n"),
        ],
    );
    let plan = book::plan(&v, Path::new("T")).unwrap();
    let part = |name: &str| {
        plan.items
            .iter()
            .find_map(|i| match i {
                Item::Part(p) if p.dir.ends_with(name) => Some(p.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no part {name}"))
    };
    // the vault's paths are OS paths (`T\A\Index.md` on Windows): compare them as vault paths with `/` (#322)
    assert_eq!(part("A").note, Some(Path::new("T").join("A").join("Index.md")), "the folder note is the vault's own path");
    let note = |name: &str| part(name).note.map(|n| rel_to_string(&n));
    assert_eq!(note("A").as_deref(), Some("T/A/Index.md"), "index.md before README.md and A.md");
    assert_eq!(note("B").as_deref(), Some("T/B/readme.md"), "README.md before B.md, any case");
    assert_eq!(note("C").as_deref(), Some("T/C/c.MD"), "the note named like the folder, any case");
    assert_eq!(note("D").as_deref(), Some("T/D/chosen.md"), "folder-note: true");
    assert_eq!(note("E"), None, "none: the part has a heading and no text");
    assert_eq!(note("F").as_deref(), Some("T/F/F.md"), "the name before the property");
    let titles = |name: &str| outline(&Plan { items: part(name).items, ..plan.clone() });
    assert_eq!(titles("A"), ["1 A", "2 README", "3 z"], "the folder note (index.md) is no chapter of its own, the other notes are");
    assert_eq!(titles("E"), ["1 e1", "2 e2"]);
    assert_eq!(part("E").title, "E");
}

// spec: BOOK-002
#[test]
fn a_folder_note_that_is_left_out_is_not_printed_but_still_orders() {
    let (v, _d) = vault_with("note-left-out", &[("T/P/index.md", "---\nexport: false\norder: [z, a]\n---\nsecret\n"), ("T/P/a.md", "x\n"), ("T/P/z.md", "x\n")]);
    let plan = book::plan(&v, Path::new("T")).unwrap();
    let Item::Part(p) = &plan.items[0] else { panic!("a part") };
    assert_eq!(p.note, None);
    assert_eq!(outline(&Plan { items: p.items.clone(), ..plan.clone() }), ["1 z", "2 a"]);
}

// spec: BOOK-004
#[test]
fn titles_come_from_front_matter_the_title_line_or_the_folder_name() {
    let (v, _d) = vault_with(
        "titles",
        &[("Shelf/261117_Plan.md", "x\n"), ("Shelf/Named.md", "---\ntitle: A better title\n---\n"), ("Shelf/Sub/Sub.md", "---\ntitle: Sub title\n---\n"), ("Shelf/Sub/a.md", "x\n"), ("Shelf/Plain/a.md", "x\n"), ("Bare/a.md", "x\n")],
    );
    let plan = book::plan(&v, Path::new("Shelf")).unwrap();
    assert_eq!(outline(&plan), ["1 Plan", "2 A better title", "3 Plain", "  3.1 a", "4 Sub title", "  4.1 a"]);
    let titles: Vec<String> = plan.lines().into_iter().map(|l| l.title).collect();
    assert_eq!(titles, ["Plan", "A better title", "Plain", "a", "Sub title", "a"], "front matter, folder name, title line without the date prefix");
    assert_eq!(plan.title, "Shelf", "no title in a folder note: the folder's name");
    assert!(plan.subtitle.is_none() && plan.author.is_none() && plan.date.is_none());
    assert_eq!(book::plan(&v, Path::new("Bare")).unwrap().title, "Bare");
    let root = book::plan(&v, Path::new("")).unwrap();
    assert_eq!(root.title, "vault", "the vault's name for the vault itself");
    let (h, _d2) = handbook("book-title");
    let hb = book::plan(&h, Path::new("Handbook")).unwrap();
    assert_eq!((hb.title.as_str(), hb.subtitle.as_deref(), hb.author.as_deref(), hb.date.as_deref()), ("The Handbook", Some("A book about notes"), Some("Ada Example"), Some("2026-11-17")));
    assert_eq!(hb.intro.as_deref(), Some(Path::new("Handbook/index.md")));
}

/// The titles of the bookmarks of a PDF, in order, with their object number and the one of their parent.
fn bookmarks(bytes: &[u8]) -> Vec<(usize, String, Option<usize>)> {
    let text = String::from_utf8_lossy(bytes);
    let mut out = Vec::new();
    for obj in text.split("\nendobj") {
        let Some((head, body)) = obj.split_once(" 0 obj\n") else { continue };
        let Some((_, rest)) = body.split_once("/Title <FEFF") else { continue };
        let digits = rest.split('>').next().unwrap();
        let units: Vec<u16> = digits.as_bytes().chunks(4).map(|c| u16::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap()).collect();
        let id: usize = head.trim().rsplit('\n').next().unwrap().trim().parse().unwrap();
        let parent = body.split_once("/Parent ").and_then(|(_, p)| p.split_whitespace().next()?.parse().ok());
        out.push((id, String::from_utf16(&units).unwrap(), parent));
    }
    out
}

fn pages(bytes: &[u8]) -> usize {
    hayro::hayro_syntax::Pdf::new(bytes.to_vec()).expect("a valid PDF").pages().len()
}

// spec: BOOK-005, BOOK-008
#[test]
fn the_book_has_a_title_page_with_the_title_subtitle_author_and_date_and_no_page_number() {
    let (v, _d) = handbook("title-page");
    let bytes = export_book(&v, Path::new("Handbook"), &opts(), None).unwrap();
    let streams = page_streams(&bytes);
    for text in ["The Handbook", "A book about notes", "Ada Example", "2026-11-17"] {
        assert!(streams[0].contains(&hex(text)), "the title page says {text}");
    }
    assert!(!streams[0].contains(&hex("Contents")), "the contents are on the next page");
    assert!(streams[1].contains(&hex("Contents")));
    assert!(!streams[0].contains(&hex("1 / ")), "no page number on the title page");
    assert!(streams[1].contains(&hex("2 / ")), "the other pages have theirs");
    let without = export_book(&v, Path::new("Handbook"), &ExportOptions { title: false, ..opts() }, None).unwrap();
    let streams = page_streams(&without);
    assert!(streams[0].contains(&hex("Contents")) && !streams[0].contains(&hex("A book about notes")), "no title page: the contents come first");
    assert!(streams[0].contains(&hex("1 / ")), "and the first page is numbered");
    let no_toc = export_book(&v, Path::new("Handbook"), &ExportOptions { toc: false, ..opts() }, None).unwrap();
    assert!(!contents(&no_toc).contains(&hex("Contents")));
    assert!(pages(&no_toc) < pages(&bytes));
}

// spec: BOOK-005
#[test]
fn every_part_and_chapter_starts_on_a_new_page_unless_asked_otherwise() {
    let (v, _d) = handbook("new-pages");
    let on = export_book(&v, Path::new("Handbook"), &opts(), None).unwrap();
    let off = export_book(&v, Path::new("Handbook"), &ExportOptions { new_page_each: false, ..opts() }, None).unwrap();
    // title page, contents, the introduction, then Getting started, Writing well, Lists, Tables, Appendix
    assert_eq!(pages(&on), 8, "a page each");
    assert!(pages(&off) < 5, "{} pages without the breaks", pages(&off));
    let streams = page_streams(&on);
    for (i, word) in [(2, "Welcome"), (3, "First"), (4, "How"), (5, "Bullets"), (6, "Grid"), (7, "Extra.")] {
        assert!(streams[i].contains(&hex(word)), "page {} starts with {word}", i + 1);
    }
}

// spec: BOOK-005
#[test]
fn the_paper_and_the_options_of_the_note_dialog_apply_to_the_whole_book() {
    let (v, _d) = handbook("paper");
    let o = ExportOptions { paper: crate::pdf::export::Paper::A5, landscape: true, page_numbers: false, ..opts() };
    let bytes = export_book(&v, Path::new("Handbook"), &o, None).unwrap();
    assert_eq!(String::from_utf8_lossy(&bytes).matches("/MediaBox [0 0 595.00 420.00]").count(), pages(&bytes), "A5 landscape on every page");
    assert!(!contents(&bytes).contains(&hex(" / ")), "page numbers off");
}

// spec: BOOK-006, BOOK-007
#[test]
fn parts_chapters_and_headings_are_numbered_by_place_and_nested_in_the_bookmarks() {
    let (v, _d) = handbook("numbers");
    let bytes = export_book(&v, Path::new("Handbook"), &opts(), None).unwrap();
    let marks = bookmarks(&bytes);
    let titles: Vec<&str> = marks.iter().map(|m| m.1.as_str()).collect();
    assert_eq!(
        titles,
        ["1 Getting started", "1.1 First steps", "2 Writing well", "Part heading", "2.1 Lists", "2.1.1 Bullets", "2.1.1.1 Nested", "2.2 Tables", "2.2.1 Grid", "3 Appendix"],
        "the `# Getting started` that says the title is not a heading again"
    );
    let id = |t: &str| marks.iter().find(|m| m.1 == t).unwrap().0;
    let parent = |t: &str| marks.iter().find(|m| m.1 == t).unwrap().2.unwrap();
    assert_eq!(parent("1.1 First steps"), id("1 Getting started"));
    assert_eq!(parent("2.1 Lists"), id("2 Writing well"));
    assert_eq!(parent("Part heading"), id("2 Writing well"), "the folder note's headings are below its part");
    assert_eq!(parent("2.1.1 Bullets"), id("2.1 Lists"));
    assert_eq!(parent("2.1.1.1 Nested"), id("2.1.1 Bullets"));
    assert_eq!(parent("2.2.1 Grid"), id("2.2 Tables"));
    assert_ne!(parent("3 Appendix"), id("2 Writing well"), "a part's chapters end with it");
    let c = contents(&bytes);
    assert!(c.contains(&hex("2.1.1.1 ")), "the numbers are printed before the headings");
    // numbering off: the same without numbers
    let plain = export_book(&v, Path::new("Handbook"), &ExportOptions { numbered_headings: false, ..opts() }, None).unwrap();
    let titles: Vec<String> = bookmarks(&plain).into_iter().map(|m| m.1).collect();
    assert_eq!(titles, ["Getting started", "First steps", "Writing well", "Part heading", "Lists", "Bullets", "Nested", "Tables", "Grid", "Appendix"]);
}

// spec: BOOK-006
#[test]
fn a_notes_own_numbering_switch_does_not_change_the_books() {
    let (v, _d) = vault_with("switch", &[("Bk/a.md", "---\nnumbered-headings: false\n---\n## One\n"), ("Bk/c.md", "## Two\n")]);
    let titles: Vec<String> = bookmarks(&export_book(&v, Path::new("Bk"), &opts(), None).unwrap()).into_iter().map(|m| m.1).collect();
    assert_eq!(titles, ["1 a", "1.1 One", "2 c", "2.1 Two"]);
}

// spec: BOOK-007
#[test]
fn the_contents_list_parts_chapters_and_first_level_headings_with_links_to_their_pages() {
    let (v, _d) = handbook("contents");
    let bytes = export_book(&v, Path::new("Handbook"), &opts(), None).unwrap();
    let streams = page_streams(&bytes);
    let toc = &streams[1];
    for label in ["1 Getting started", "1.1 First steps", "2 Writing well", "2.1 Lists", "2.1.1 Bullets", "2.2 Tables", "2.2.1 Grid", "3 Appendix"] {
        assert!(toc.contains(&hex(label)), "the contents have {label}");
    }
    for left_out in ["Nested", "Draft", "Part heading"] {
        assert!(!toc.contains(&hex(left_out)), "{left_out} is not in the contents: only the first level of headings of a chapter");
    }
    assert!(toc.contains(&hex("8")), "the page of the appendix: the eighth");
    let (page_ids, targets) = page_ids_and_link_targets(&bytes);
    assert_eq!(targets.len(), 13, "8 lines of the contents and 5 words of links inside the book (a link has a place per word)");
    assert!(targets.iter().all(|t| page_ids.contains(t)));
    // the contents link to the pages the chapters are on: the first eight links of the file
    assert_eq!(targets.iter().filter(|t| **t == page_ids[7]).count(), 1, "the appendix is linked from the contents only");
}

// spec: BOOK-018
#[test]
fn the_introduction_follows_the_contents_on_a_new_page_unless_asked_otherwise() {
    let (v, _d) = handbook("tocbreak");
    let page_of = |bytes: &[u8], word: &str| page_streams(bytes).iter().position(|p| p.contains(&hex(word))).unwrap_or_else(|| panic!("{word} is on no page"));
    let with = export_book(&v, Path::new("Handbook"), &opts(), None).unwrap();
    assert_eq!(page_of(&with, "Contents"), 1);
    assert_eq!(page_of(&with, "Welcome"), 2, "the introduction starts the page after the contents");
    // off: the introduction follows the contents on the same page, and the first chapter still starts its own
    let off = ExportOptions { toc_break: false, ..opts() };
    let without = export_book(&v, Path::new("Handbook"), &off, None).unwrap();
    assert_eq!(page_of(&without, "Welcome"), 1, "below the contents");
    assert_eq!(page_of(&without, "things"), page_of(&with, "things") - 1, "the chapters start pages as before, one page earlier");
    // the top folder note says it
    let text = HANDBOOK[0].1.replace("---\ntitle", "---\nprint-toc-page-break: false\ntitle");
    let said = ExportOptions::for_note().with_toc_break_property(&text);
    assert!(!said.toc_break);
    // without contents there is nothing to break after
    let none = export_book(&v, Path::new("Handbook"), &ExportOptions { toc: false, ..opts() }, None).unwrap();
    assert_eq!(page_of(&none, "Welcome"), 1);
}

// spec: BOOK-008
#[test]
fn a_page_of_a_chapter_has_its_title_at_the_top_but_not_its_first_page() {
    let long: String = (1..=140).map(|n| format!("Line {n} of a long chapter that goes on and on.\n\n")).collect();
    let (v, _d) = vault_with("header", &[("Bk/Long.md", &long), ("Bk/Short.md", "short\n")]);
    let bytes = export_book(&v, Path::new("Bk"), &opts(), None).unwrap();
    let n = pages(&bytes);
    let long_pages = n - 3; // the title page, the contents and the short chapter are the others
    assert!(long_pages >= 3, "a chapter of several pages: {long_pages}");
    let c = contents(&bytes);
    let count = |s: &str| c.matches(&hex(s)).count();
    assert_eq!(count("1 Long"), 1 + (long_pages - 1), "the contents, and every page of the chapter but its first");
    assert_eq!(count("2 Short"), 1, "a chapter of one page has no header");
    let streams = page_streams(&bytes);
    assert!(!streams[2].contains(&hex("1 Long")), "the first page of the chapter has none");
    assert!(streams[3].contains(&hex("1 Long")), "the second page of the chapter has it");
    let off = export_book(&v, Path::new("Bk"), &ExportOptions { title: false, toc: false, ..opts() }, None).unwrap();
    assert!(!page_streams(&off)[0].contains(&hex("1 Long")), "the first page of the first chapter has none");
}

// spec: BOOK-009
#[test]
fn a_link_to_a_note_of_the_book_goes_to_its_page_or_heading_and_other_links_are_text() {
    let (v, _d) = handbook("links");
    let bytes = export_book(&v, Path::new("Handbook"), &opts(), None).unwrap();
    let (page_ids, targets) = page_ids_and_link_targets(&bytes);
    let streams = page_streams(&bytes);
    let grid_page = streams.iter().rposition(|s| s.contains(&hex("Grid"))).unwrap();
    assert_eq!(targets.iter().filter(|t| **t == page_ids[grid_page]).count(), 4, "[[Tables#Grid|the grid]], two words, and the two lines of the contents");
    let intro = &streams[2];
    assert!(intro.contains(&hex("Getting")) && intro.contains(&hex("Writing")));
    assert_eq!(targets.iter().filter(|t| **t == page_ids[3]).count(), 4, "[[Getting started]] of the introduction, two words, and the two lines of the contents");
    let c = contents(&bytes);
    assert!(c.contains(&hex("the ")) && c.contains(&hex("Outside")), "a link to a note outside the book is its text");
    assert!(!c.contains(&hex("[[")), "no link is printed with its brackets");
    assert!(String::from_utf8_lossy(&bytes).contains("/URI (https://example.com)"), "web links stay web links");
}

// spec: BOOK-010
#[test]
fn the_export_counts_the_notes_and_can_be_stopped() {
    let (v, _d) = handbook("progress");
    let p = Progress::default();
    export_book(&v, Path::new("Handbook"), &opts(), Some(&p)).unwrap();
    assert_eq!((p.done.load(Ordering::SeqCst), p.total.load(Ordering::SeqCst)), (6, 6), "the introduction, the parts and the chapters");
    let stopped = Progress::default();
    stopped.cancel.cancel();
    let e = export_book(&v, Path::new("Handbook"), &opts(), Some(&stopped)).unwrap_err();
    assert!(e.contains("cancelled"), "{e}");
}

// spec: BOOK-011
#[test]
fn the_command_line_export_writes_a_pdf_and_says_why_it_cannot() {
    let (_, d) = handbook("cli");
    let out = d.join("out/book.pdf");
    export_folder(&d.join("Handbook"), std::path::Path::new(""), &out, false, None, None).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    // the folder is the vault: its notes are the chapters
    assert!(page_streams(&bytes)[0].contains(&hex("Handbook")), "the title: the folder's name");
    assert!(bookmarks(&bytes).iter().any(|m| m.1 == "1 Getting started"));
    // the folder inside a vault that holds it (CLI-021)
    let inside = d.join("out/inside.pdf");
    export_folder(&d, std::path::Path::new("Handbook"), &inside, false, None, None).unwrap();
    assert!(bookmarks(&std::fs::read(&inside).unwrap()).iter().any(|m| m.1 == "1 Getting started"));
    assert!(export_folder(&d, std::path::Path::new("Missing"), &d.join("z.pdf"), false, None, None).unwrap_err().contains("not a folder"));
    assert!(export_folder(&d.join("nothing"), std::path::Path::new(""), &d.join("x.pdf"), false, None, None).unwrap_err().contains("not a folder"));
    assert!(!d.join("nothing").exists(), "a folder that is not there is not made");
    std::fs::create_dir_all(d.join("empty")).unwrap();
    assert!(export_folder(&d.join("empty"), std::path::Path::new(""), &d.join("y.pdf"), false, None, None).unwrap_err().contains("no notes"));
    assert!(!d.join("y.pdf").exists());
}

/// The text of a note that is code, inline or fenced: what is printed as written.
fn code_text(text: &str) -> String {
    let fenced = crate::markdown::fenced_code_lines(text);
    let mut out = String::new();
    for (i, (_, line)) in crate::markdown::lines_with_offsets(text).into_iter().enumerate() {
        if fenced.get(i).copied().unwrap_or(false) {
            out.push_str(line);
        } else {
            crate::markdown::inline_code_ranges(line).into_iter().for_each(|r| out.push_str(&line[r]));
        }
        out.push('\n');
    }
    out
}

/// The first stream that draws `title`: the title page. (`page_streams` takes the stream of a picture for a page
/// when its bytes happen to contain " Tf".)
fn title_stream(bytes: &[u8], title: &str) -> String {
    page_streams(bytes).into_iter().find(|s| s.contains(&hex(title)) && s.contains("BT")).unwrap()
}

/// The `[x, y, width, height]` (PDF points, y from the page's foot) of the pictures on the title page.
fn logo_boxes(bytes: &[u8], title: &str) -> Vec<[f32; 4]> {
    title_stream(bytes, title)
        .lines()
        .filter(|l| l.starts_with("q ") && l.contains(" cm /Im"))
        .map(|l| {
            let n: Vec<f32> = l.split_whitespace().skip(1).take(6).filter_map(|v| v.parse().ok()).collect();
            [n[4], n[5], n[0], n[3]]
        })
        .collect()
}

/// The y (from the page's foot) of the baseline of the line of page 1 that says `word`.
fn text_y(bytes: &[u8], word: &str) -> f32 {
    let line = title_stream(bytes, word).lines().find(|l| l.contains(&hex(word))).unwrap().to_string();
    let tm: Vec<&str> = line.split(" Tm").next().unwrap().split_whitespace().collect();
    tm[tm.len() - 1].parse().unwrap()
}

/// A tiny PNG of a given size for a logo.
fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(w, h, image::Rgba([105, 65, 198, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A book `B` whose folder note has `logo: <logo>`; a PNG is written at `png_at` (a path in the vault).
fn vault_with_logo(tag: &str, logo: Option<&str>, png_at: Option<&str>) -> (Vault, test_dir::TestDir) {
    let front = logo.map_or(String::new(), |l| format!("logo: {l}\n"));
    let (_, dir) = vault_with(tag, &[("B/index.md", &format!("---\ntitle: Logo book\n{front}---\nHello.\n")), ("B/One.md", "x\n")]);
    if let Some(at) = png_at {
        std::fs::create_dir_all(dir.join(at).parent().unwrap()).unwrap();
        std::fs::write(dir.join(at), png(40, 20)).unwrap();
    }
    (Vault::open(&dir).unwrap(), dir)
}

// spec: BOOK-019
#[test]
fn a_logo_of_the_folder_note_is_a_picture_centred_above_the_title_on_page_1() {
    for (value, at) in [("B/z_media/logo.png", "B/z_media/logo.png"), ("![[logo.png]]", "B/z_media/logo.png"), ("\"[[logo.png|the logo]]\"", "B/z_media/logo.png"), ("logo.png", "B/logo.png")] {
        let (v, _d) = vault_with_logo("logo", Some(value), Some(at));
        let bytes = export_book(&v, Path::new("B"), &opts(), None).unwrap();
        let boxes = logo_boxes(&bytes, "Logo book");
        assert_eq!(boxes.len(), 1, "{value}: one picture on the title page");
        let [x, y, w, h] = boxes[0];
        assert!((h - 100.0).abs() < 0.1 && (w - 200.0).abs() < 0.1, "{value}: 100 pt high, the picture's shape: {w} x {h}");
        assert!((x + w / 2.0 - 595.28 / 2.0).abs() < 1.0, "{value}: centred, x = {x}");
        assert!(y > text_y(&bytes, "Logo book"), "{value}: above the title (the PDF's y goes up)");
    }
}

// spec: BOOK-019
#[test]
fn no_logo_property_means_no_picture_and_no_title_page_means_none_either() {
    let (v, _d) = vault_with_logo("no-logo", None, Some("B/logo.png"));
    assert!(logo_boxes(&export_book(&v, Path::new("B"), &opts(), None).unwrap(), "Logo book").is_empty());
    let (v, _d) = vault_with_logo("no-title", Some("logo.png"), Some("B/logo.png"));
    let bytes = export_book(&v, Path::new("B"), &ExportOptions { title: false, ..opts() }, None).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("/Subtype /Image"));
}

// spec: BOOK-019
#[test]
fn a_missing_or_unreadable_logo_is_skipped_with_a_reason_and_the_export_goes_on() {
    let (v, _d) = vault_with_logo("missing", Some("nothing.png"), None);
    let plan = book::plan(&v, Path::new("B")).unwrap();
    let why = crate::pdf::book_export::logo_picture(&v, &plan).unwrap_err();
    assert!(why.contains("nothing.png") && why.contains("not a file of the vault"), "{why}");
    let bytes = export_book(&v, Path::new("B"), &opts(), None).unwrap();
    assert!(logo_boxes(&bytes, "Logo book").is_empty(), "the title page is there without the picture");
    let (_, d) = vault_with_logo("broken", Some("logo.png"), None);
    std::fs::write(d.join("B/logo.png"), "not a picture").unwrap();
    let v = Vault::open(&d).unwrap();
    let plan = book::plan(&v, Path::new("B")).unwrap();
    let why = crate::pdf::book_export::logo_picture(&v, &plan).unwrap_err();
    assert!(why.contains("cannot be read as a picture"), "{why}");
    assert!(logo_boxes(&export_book(&v, Path::new("B"), &opts(), None).unwrap(), "Logo book").is_empty());
}

// spec: BOOK-012, BOOK-019, BOOK-026, PDF-010
#[test]
fn the_user_guide_is_a_book_with_every_note_once_in_the_order_of_start_here() {
    let guide = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/userguide");
    let v = Vault::open(&guide).unwrap();
    let plan = book::plan(&v, Path::new("")).unwrap();
    assert_eq!((plan.title.as_str(), plan.intro.as_deref()), ("Shale user guide", Some(Path::new("Start here.md"))));
    assert!(plan.subtitle.is_some(), "a subtitle for the title page");
    // every note of the guide but the excluded ones is in the book, once (a contact note, and the sample board, which is no chapter)
    let printed = plan.notes();
    let mut all: Vec<PathBuf> = v.files.iter().filter(|f| f.kind == crate::vault::FileKind::Note).map(|f| f.rel.clone()).collect();
    // the sample thesis is a book of its own and is left out (BOOK-026)
    all.retain(|n| n != Path::new("People/Ada Example.md") && n != Path::new("Guide board.md") && !n.starts_with("Thesis sample"));
    let mut sorted = printed.clone();
    sorted.sort();
    all.sort();
    assert_eq!(sorted, all, "every note once: {printed:?}");
    assert!(v.notes[Path::new("People/Ada Example.md")].text.contains("export: false"));
    assert!(v.notes[Path::new("Guide board.md")].text.contains("export: false"));
    // the chapters come in the order of the links of "Start here"
    let start = &v.notes[Path::new("Start here.md")].text;
    let mut linked: Vec<PathBuf> = Vec::new();
    for l in crate::markdown::find_links(start).into_iter().filter(|l| !l.embed) {
        if let Some(t) = v.resolve(&l.target, Some(Path::new("Start here.md"))) {
            if !linked.contains(&t) {
                linked.push(t);
            }
        }
    }
    assert!(linked.len() >= 20, "the guide links its chapters: {linked:?}");
    assert_eq!(&printed[1..1 + linked.len()], linked.as_slice(), "in the order of Start here");
    // the PDF
    let bytes = export_book(&v, Path::new(""), &opts(), None).unwrap();
    let raw = String::from_utf8_lossy(&bytes);
    let c = contents(&bytes);
    let marks = bookmarks(&bytes);
    assert!(raw.contains("/Type /Outlines") && marks.len() > printed.len(), "bookmarks for every chapter and heading");
    assert_eq!(marks.iter().filter(|m| m.1 == "1 Notes and links").count(), 1);
    assert!(c.matches(&hex("1 Notes and links")).count() > 2, "the contents and the running header of the chapter's later pages");
    assert!(c.contains(&hex("Contents")) && c.contains(&hex("Shale user guide")));
    // the Shale logo is on the title page, above the title (BOOK-019)
    assert_eq!(plan.logo.as_deref(), Some("z_media/shale-logo.webp"));
    let why = crate::pdf::book_export::logo_picture(&v, &plan).err();
    assert_eq!((why, logo_boxes(&bytes, "Shale user guide").len()), (None, 1), "the guide's logo is on page 1");
    // every character of the guide has a glyph in the PDF fonts (PDF-010): arrows, ellipses, calendars
    let missing: std::collections::BTreeSet<char> = printed.iter().flat_map(|n| v.notes[n].text.chars()).filter(|c| !crate::pdf::write::has_glyph(*c)).collect();
    assert!(missing.is_empty(), "no glyph for {missing:?}");
    // no link is printed as its markup: a word of the brackets that code does not have is not in the PDF
    // (words are drawn one by one)
    let mut words = std::collections::BTreeSet::new();
    let mut code = std::collections::BTreeSet::new();
    for rel in &printed {
        let text = &v.notes[rel].text;
        code.extend(code_text(text).replace('`', "").split_whitespace().map(str::to_string));
        for l in crate::markdown::find_links(text) {
            words.extend(text[l.range].split_whitespace().filter(|w| w.contains("[[") || w.contains("]]")).map(str::to_string));
        }
    }
    assert!(words.len() > 20);
    assert!(c.contains(&hex("[[wiki")), "code that shows a link is printed as written");
    let shown: Vec<&String> = words.iter().filter(|w| !code.iter().any(|c| c.contains(w.as_str())) && c.contains(&hex(w))).collect();
    assert!(shown.is_empty(), "printed with their brackets: {shown:?}");
    assert!(!c.contains(&hex("Back to [[")), "the link of every chapter is a link");
}

// spec: BOOK-006, PDF-011, PDF-012
#[test]
fn footnotes_link_within_their_own_chapter_and_math_is_drawn_in_a_book() {
    let (v, _d) = vault_with("notes", &[("Book/One.md", "# One\n\nfirst claim[^1]\n\n[^1]: firstdef\n\n$$\\frac{a}{b}$$\n"), ("Book/Two.md", "# Two\n\nsecond claim[^1]\n\n[^1]: seconddef\n")]);
    let bytes = export_book(&v, Path::new("Book"), &ExportOptions { toc: false, ..opts() }, None).unwrap();
    let streams = page_streams(&bytes);
    let (ids, targets) = page_ids_and_link_targets(&bytes);
    let first = streams.iter().position(|s| s.contains(&hex("firstdef"))).unwrap();
    let second = streams.iter().position(|s| s.contains(&hex("seconddef"))).unwrap();
    assert_ne!(first, second, "the chapters are on pages of their own");
    for (page, def) in [(first, "firstdef"), (second, "seconddef")] {
        assert_eq!(targets.iter().filter(|t| **t == ids[page]).count(), 1, "the one reference of the chapter links to its own definition {def}");
    }
    let c = streams[first].as_str();
    assert!(!c.contains(&hex("[^1")) && !c.contains(&hex("frac")), "no raw footnote or TeX text");
    assert!(c.matches(" f Q").count() >= 3, "the formula is drawn as outlines: {}", c.matches(" f Q").count());
}

// spec: BOOK-002
#[test]
fn a_folder_note_path_joined_with_the_os_separator_reads_as_a_vault_path_with_slashes() {
    // the vault scan joins a note's path with the OS separator; shown or compared as text it has `/` (#322)
    assert_eq!(rel_to_string(&Path::new("T").join("A").join("Index.md")), "T/A/Index.md");
    #[cfg(windows)]
    assert_eq!(rel_to_string(Path::new(r"T\A\Index.md")), "T/A/Index.md");
}

fn dataflow_doc(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/dataflow").join(name)
}

// spec: DEV-026, DEV-029
#[test]
fn dev_029_dataflow_of_a_book_export() {
    let (v, _d) = handbook("dataflow-book");
    let flow = crate::dataflow::record(|| {
        export_book(&v, Path::new("Handbook"), &opts(), None).unwrap();
    });
    crate::dataflow::verify(&dataflow_doc("book-export.md"), "book_export", &crate::dataflow::render_mermaid(&flow));
}

// spec: DEV-026, DEV-029
#[test]
fn dev_029_dataflow_of_a_folder_export_to_a_file() {
    let (_v, d) = handbook("dataflow-folder");
    let out = test_dir::TestDir::new("dataflow-folder-out");
    let file = out.join("pdf").join("Handbook.pdf");
    let flow = crate::dataflow::record(|| {
        crate::pdf::book_export::export_folder(&d, Path::new("Handbook"), &file, false, None, None).unwrap();
    });
    assert!(std::fs::read(&file).unwrap().starts_with(b"%PDF"));
    crate::dataflow::verify(&dataflow_doc("pdf-export-folder.md"), "pdf_export_folder", &crate::dataflow::render_mermaid(&flow));
}

// spec: DEV-026, DEV-029
#[test]
fn dev_029_dataflow_of_a_note_export() {
    let (v, d) = handbook("dataflow-note");
    let rel = Path::new("Handbook/Getting started.md");
    let text = std::fs::read_to_string(d.join(rel)).unwrap();
    let flow = crate::dataflow::record(|| {
        crate::pdf::export::export_note(&v, rel, &text, &opts()).unwrap();
    });
    crate::dataflow::verify(&dataflow_doc("pdf-export.md"), "pdf_export", &crate::dataflow::render_mermaid(&flow));
}

// spec: BOOK-022, PDF-036, PDF-037
#[test]
fn book_022_a_book_has_one_font_the_top_notes_and_a_chapters_own_is_ignored_with_a_warning() {
    use crate::pdf::book_export::export_book_made;
    use crate::pdf::export_fonts_tests::{base_fonts, family, font_of, Env, FOUR};
    let e = Env::new("book");
    let fonts = e.root.join("fonts");
    family(&fonts, "Test Serif", &FOUR);
    family(&fonts, "Test Sans", &[(400, false), (700, false)]);
    family(&fonts, "Test Mono", &[(400, false)]);
    std::fs::create_dir_all(e.root.join("Book")).unwrap();
    let files =
        [("Book/index.md", "---\ntitle: Zbook\nsubtitle: Zsub\nprint-font: Test Serif\nprint-font-mono: Test Mono\n---\nZintro\n"), ("Book/One.md", "---\nprint-font: Test Sans\n---\nZone\n\n```\nZcode\n```\n"), ("Book/Two.md", "Ztwo\n")];
    for (name, text) in files {
        std::fs::write(e.root.join(name), text).unwrap();
    }
    let vault = Vault::open(&e.root).unwrap();
    let opts = e.opts(crate::fonts::resolve::Values::default());
    let made = export_book_made(&vault, Path::new("Book"), &ExportOptions { title: true, toc: true, ..opts }, None).unwrap();
    // the chapter's font is ignored, once, and says so
    assert_eq!(made.warnings.len(), 1, "{:?}", made.warnings);
    assert!(made.warnings[0].contains("“One”") && made.warnings[0].contains("ignored"), "{:?}", made.warnings);
    // the chapters, the intro, the front and the contents are in the book's font; code in its mono font
    for text in ["Zintro", "Zone", "Ztwo", "Zsub"] {
        assert!(font_of(&made.bytes, text).ends_with("TestSerif-400"), "{text}");
    }
    assert!(font_of(&made.bytes, "Zcode").ends_with("TestMono-400"), "code of a chapter is in the top note's mono font");
    assert!(font_of(&made.bytes, "Zbook").ends_with("TestSerif-700"), "the title page");
    assert!(font_of(&made.bytes, "Contents").ends_with("TestSerif-700"), "the contents");
    assert!(!base_fonts(&made.bytes).iter().any(|n| n.contains("TestSans")), "the chapter's font is not embedded");
}

// ---------------------------------------------------------------- the thesis syntax of a book (#649)

/// A three-chapter thesis: the top folder note holds the book's properties and cites `b`, each
/// chapter has a figure and refers to the others, the last has a table, an equation and a section.
fn thesis_book(tag: &str, top_properties: &str, extra: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let top = format!("---\norder: [One, Two, Three]\nbibliography: refs.bib\n{top_properties}---\nThe book starts with [@b].\n");
    let one = "# One {#sec:one}\n\n![[plot.png|First plot]]{#fig:one}\n\nSee @fig:two, and @tbl:t of @sec:three. Cited [@a].\n";
    let two = "# Two {#sec:two}\n\n![[plot.png|Second plot]]{#fig:two}\n\nBack to @fig:one and [-@fig:one], as [@a; @b] say.\n";
    let three = "# Three {#sec:three}\n\n## Method {#sec:method}\n\n| x | y |\n|---|---|\n| cellone | celltwo |\n: Runs of the day {#tbl:t}\n\n$$ E = mc^2 $$ {#eq:e}\n\nBack in @sec:two, @eq:e and @fig:two. See @sec:method.\n";
    let mut files = vec![("refs.bib", crate::pdf::thesis_tests::BIB), ("Thesis/Thesis.md", top.as_str()), ("Thesis/One.md", one), ("Thesis/Two.md", two), ("Thesis/Three.md", three)];
    files.extend_from_slice(extra);
    let dir = test_dir::TestDir::with_name(&format!("book-thesis-{tag}"), "vault");
    std::fs::create_dir_all(dir.join("Thesis")).unwrap();
    image::RgbaImage::from_pixel(40, 30, image::Rgba([230, 20, 20, 255])).save(dir.join("plot.png")).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
    (Vault::open(&dir).unwrap(), dir)
}

fn thesis_opts() -> ExportOptions {
    ExportOptions { title: false, toc: false, page_numbers: false, ..ExportOptions::for_note() }
}

fn made(v: &Vault, opts: &ExportOptions) -> crate::pdf::export_fonts::Made {
    crate::pdf::book_export::export_book_made(v, Path::new("Thesis"), opts, None).unwrap()
}

// spec: BOOK-020
#[test]
fn book_020_the_built_in_book_numbers_per_chapter_or_continuously_and_a_reference_finds_a_label_of_another_chapter() {
    let (v, _d) = thesis_book("numbers", "", &[]);
    let m = made(&v, &thesis_opts());
    let t = crate::pdf::thesis_tests::drawn(&m.bytes);
    // per chapter (the default of a book): the chapter's number before the counter, in reading order
    for want in [
        "Figure 1.1: First plot",
        "Figure 2.1: Second plot",
        "Table 3.1: Runs of the day",
        "(3.1)",
        "See Figure 2.1, and Table 3.1 of Chapter 3.",
        "Back to Figure 1.1 and 1.1,",
        "Back in Chapter 2, Equation (3.1) and Figure 2.1. See Section 3.1.",
    ] {
        assert!(t.contains(want), "{want} in {t}");
    }
    assert!(!t.contains("{#") && !t.contains('@'), "no label or reference is left as written: {t}");
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    // the references are links: to the chapter that has the label (each chapter starts a page)
    let (pages, links) = page_ids_and_link_targets(&m.bytes);
    // (the first page is the top note's text)
    for (page, why) in [(1, "Back to Figure 1.1 of chapter Two"), (2, "See Figure 2.1 of chapter One"), (3, "Chapter 3 and Table 3.1 of chapter One")] {
        assert!(links.contains(&pages[page]), "{why}: {links:?} {pages:?}");
    }
    // continuous: the top folder note says so
    let (v2, _d2) = thesis_book("continuous", "float-numbering: continuous\n", &[]);
    let t = crate::pdf::thesis_tests::drawn(&made(&v2, &thesis_opts()).bytes);
    for want in ["Figure 1: First plot", "Figure 2: Second plot", "Table 1: Runs of the day", "(1)", "See Figure 2, and Table 1 of Chapter 3."] {
        assert!(t.contains(want), "{want} in {t}");
    }
}

// spec: BOOK-020
#[test]
fn book_020_a_chapters_own_numbering_and_caption_properties_are_ignored() {
    let three = "---\nfloat-numbering: continuous\ntable-caption: below\n---\n# Three {#sec:three}\n\n| x | y |\n|---|---|\n| cellone | celltwo |\n: Runs of the day {#tbl:t}\n\nSee @tbl:t.\n";
    let (v, _d) = thesis_book("own", "", &[("Thesis/Three.md", three)]);
    let t = crate::pdf::thesis_tests::drawn(&made(&v, &thesis_opts()).bytes);
    assert!(t.contains("Table 3.1: Runs of the day") && t.contains("Figure 2.1: Second plot"), "the top note's per chapter counts: {t}");
    assert!(t.find("Table 3.1").unwrap() < t.find("cellone").unwrap(), "the table's caption stays above it, as the book says: {t}");
}

// spec: BOOK-020, BOOK-021
#[test]
fn book_020_what_does_not_resolve_in_the_book_is_a_warning_that_names_the_notes() {
    let two = "# Two\n\n![[plot.png|Second plot]]{#fig:one}\n\nSee @fig:nowhere and [@zzz].\n";
    let (v, _d) = thesis_book("warn", "", &[("Thesis/Two.md", two), ("Thesis/Three.md", "---\nbibliography: other.bib\n---\n# Three\n\nPlain.\n")]);
    let w = made(&v, &thesis_opts()).warnings;
    for want in [
        "The label {#fig:one} is in “One” and again in “Two”: the first one counts",
        "The note “Two” refers to @fig:nowhere and no note of the book has {#fig:nowhere}: it stays text",
        "The key “zzz” cited in the note “Two” is not in the bibliography: the citation stays text",
        "The note “Three” names a bibliography of its own",
    ] {
        assert!(w.iter().any(|m| m.starts_with(want)), "{want} in {w:?}");
    }
}

// spec: BOOK-021
#[test]
fn book_021_the_built_in_book_has_one_bibliography_at_the_end_and_in_the_contents() {
    let (v, _d) = thesis_book("bib", "citation-style: numeric\n", &[]);
    let opts = ExportOptions { toc: true, toc_break: false, ..thesis_opts() };
    let m = made(&v, &opts);
    let t = crate::pdf::thesis_tests::drawn(&m.bytes);
    // `b` is cited first (the top note), so it is [1]; `a`, cited in two chapters, is one entry [2]
    assert!(t.contains("Cited [2].") && t.contains("as [1, 2] say."), "{t}");
    assert!(!t.contains("[3]"), "{t}");
    assert_eq!(t.matches("Schulz").count(), 1, "one entry for a key cited in several notes: {t}");
    assert_eq!(t.matches("Meier").count(), 1, "{t}");
    assert_eq!(t.matches("References").count(), 2, "the heading and its line of the contents: {t}");
    assert!(t.rfind("Back in Chapter 2").unwrap() < t.rfind("References").unwrap(), "after the last chapter: {t}");
    // a link from the citations to the entries, which are on the last page
    let (pages, links) = page_ids_and_link_targets(&m.bytes);
    assert!(links.contains(pages.last().unwrap()), "the citations link to the page of the bibliography: {links:?} {pages:?}");
}

// spec: BOOK-021
#[test]
fn book_021_the_marker_of_a_chapter_puts_the_bibliography_there() {
    let two = "# Two {#sec:two}\n\n![[plot.png|Second plot]]{#fig:two}\n\nBack to @fig:one, as [@a; @b] say.\n\n<!-- shale: bibliography -->\n\nAfter the marker.\n";
    let (v, _d) = thesis_book("marker", "", &[("Thesis/Two.md", two)]);
    let t = crate::pdf::thesis_tests::drawn(&made(&v, &thesis_opts()).bytes);
    assert_eq!(t.matches("References").count(), 1, "once: {t}");
    assert!(t.find("References").unwrap() < t.find("After the marker.").unwrap(), "{t}");
    assert!(t.find("After the marker.").unwrap() < t.find("Back in").unwrap(), "chapter three follows: {t}");
    assert!(!t.contains("shale: bibliography"), "{t}");
}

// ---------------------------------------------------------------- front matter and appendix (#651)

const ABSTRACT: &str = "---\nthesis-part: abstract\n---\nThe abstract text.\n";
const DECLARATION: &str = "---\nthesis-part: declaration\n---\nI wrote this myself.\n";
const APPENDIX: &str = "---\nthesis-part: appendix\n---\n# Notes\n\n![[plot.png|Extra plot]]{#fig:extra}\n\nSee @fig:extra.\n";
const FRONT: [(&str, &str); 3] = [("Thesis/Abstract.md", ABSTRACT), ("Thesis/Declaration.md", DECLARATION), ("Thesis/Notes.md", APPENDIX)];

fn pages_of(v: &Vault, opts: &ExportOptions) -> (Vec<String>, String) {
    let m = made(v, opts);
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    (crate::pdf::thesis_tests::drawn_pages(&m.bytes), String::from_utf8_lossy(&m.bytes).into_owned())
}

// spec: PDF-033
#[test]
fn pdf_033_the_front_matter_comes_first_with_roman_page_numbers_and_chapter_1_is_page_1() {
    let (v, _d) = thesis_book("front", "", &FRONT);
    let opts = ExportOptions { title: true, toc: true, page_numbers: true, ..ExportOptions::for_note() };
    let (pages, raw) = pages_of(&v, &opts);
    let page_of = |what: &str| pages.iter().position(|p| p.contains(what)).unwrap_or_else(|| panic!("{what:?} is on no page: {pages:?}"));
    // the order: title page, contents, the front matter, then the chapters
    let (contents, abstract_page, declaration, one, three, notes) = (page_of("Contents"), page_of("The abstract text."), page_of("I wrote this myself."), page_of("First plot"), page_of("Runs of the day"), page_of("Extra plot"));
    assert!(contents < abstract_page && abstract_page < declaration && declaration < one && one < three && three < notes, "{pages:?}");
    // the front pages are i, ii, … (the title page has no number), chapter 1 is "1 / n" of the main matter
    assert!(!pages[0].contains(" / "), "no number on the title page: {}", pages[0]);
    assert!(pages[abstract_page].ends_with(&crate::pdf::write::roman(abstract_page + 1)), "{}", pages[abstract_page]);
    let main = pages.len() - one;
    assert!(pages[one].ends_with(&format!("1 / {main}")), "{}", pages[one]);
    assert!(pages[notes].ends_with(&format!("{} / {main}", notes - one + 1)), "{}", pages[notes]);
    // the contents list the pages as they are numbered: the abstract in Roman, chapter One as 1
    assert!(pages[contents].contains("Abstract") && pages[contents].contains("Declaration"), "{}", pages[contents]);
    // a reader's page labels say the same
    assert!(raw.contains(&format!("/PageLabels << /Nums [0 << /S /r >> {one} << /S /D >>] >>")), "front matter pages {one}");
}

// spec: PDF-033
#[test]
fn pdf_033_front_matter_headings_are_not_numbered_and_the_chapters_after_them_count_from_1() {
    let (v, _d) = thesis_book("front-numbers", "", &FRONT);
    let (pages, _) = pages_of(&v, &ExportOptions { title: false, toc: true, page_numbers: false, toc_break: false, ..ExportOptions::for_note() });
    let t = pages.concat();
    assert!(t.contains("Abstract") && t.contains("Declaration"), "{t}");
    assert!(!t.contains("1 Abstract") && !t.contains("1  Abstract") && !t.contains("1  Declaration"), "the front matter has no number: {t}");
    assert!(t.contains("1  One") && t.contains("2  Two") && t.contains("3  Three"), "the first chapter is 1: {t}");
    assert!(t.contains("Figure 1.1: First plot"), "{t}");
}

// spec: PDF-033
#[test]
fn pdf_033_an_appendix_chapter_is_lettered_and_its_figures_are_a_1() {
    let (v, _d) = thesis_book("appendix", "", &[("Thesis/Notes.md", APPENDIX), ("Thesis/Notes B.md", "---\nthesis-part: appendix\n---\n# Notes B\n\n![[plot.png|Second extra]]{#fig:more}\n\nBack to @fig:extra.\n")]);
    let opts = ExportOptions { title: false, toc: true, toc_break: false, page_numbers: false, ..ExportOptions::for_note() };
    let (pages, raw) = pages_of(&v, &opts);
    let t = pages.concat();
    for want in ["A  Notes", "B  Notes B", "Figure A.1: Extra plot", "Figure B.1: Second extra", "See Figure A.1.", "Back to Figure A.1.", "Table 3.1: Runs of the day"] {
        assert!(t.contains(want), "{want} in {t}");
    }
    // after the last chapter, in the contents with its letter
    assert!(t.rfind("A  Notes").unwrap() > t.rfind("Back in Chapter 2").unwrap(), "{t}");
    assert!(t.contains("A Notes"), "the contents: {t}");
    // an appendix alone changes no page numbers
    assert!(!raw.contains("/PageLabels"), "no front matter, no labels");
    // the reading order shows it with its letter, before it the chapters with theirs
    let plan = book::plan(&v, Path::new("Thesis")).unwrap();
    assert_eq!(outline(&plan), ["1 One", "2 Two", "3 Three", "A Notes", "B Notes B"]);
}

// spec: PDF-033
#[test]
fn pdf_033_the_plan_puts_the_front_matter_first_without_a_number_and_the_appendix_last() {
    let (v, _d) = thesis_book("plan", "", &[("Thesis/Zz Abstract.md", ABSTRACT), ("Thesis/Notes.md", APPENDIX)]);
    let plan = book::plan(&v, Path::new("Thesis")).unwrap();
    assert_eq!(outline(&plan), ["– Zz Abstract", "1 One", "2 Two", "3 Three", "A Notes"]);
}

// spec: PDF-041
#[test]
fn pdf_041_the_built_in_book_has_one_list_of_the_abbreviations_of_all_its_chapters_at_the_marker() {
    let one = "# One {#sec:one}\n\n```abbreviations\nml: ML | Machine Learning\n```\n\nWe use @abbr:ml here.\n";
    let two = "# Two {#sec:two}\n\n![[plot.png|First plot]]{#fig:one}\n\n![[plot.png|Second plot]]{#fig:two}\n\n```abbreviations\ncpu: CPU | Central Processing Unit\n```\n\nSee @abbr:ml and @abbr:cpu.\n\n<!-- shale: list-of-abbreviations -->\n\nAfter the marker.\n";
    let (v, _d) = thesis_book("abbr", "", &[("Thesis/One.md", one), ("Thesis/Two.md", two)]);
    let opts = ExportOptions { toc: true, toc_break: false, ..thesis_opts() };
    let m = made(&v, &opts);
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    let t = crate::pdf::thesis_tests::drawn(&m.bytes);
    // the long form once, in the first chapter, the short form after, whatever chapter the definition is in
    assert!(t.contains("We use Machine Learning (ML) here.") && t.contains("See ML and Central Processing Unit (CPU)."), "{t}");
    assert_eq!(t.matches("List of Abbreviations").count(), 2, "the heading and its line of the contents: {t}");
    let list = &t[t.rfind("List of Abbreviations").unwrap()..];
    assert!(list.find("CPU").unwrap() < list.find("ML").unwrap() && list.find("ML").unwrap() < list.find("After the marker.").unwrap(), "both definitions in the one list: {list}");
    assert!(!t.contains("```") && !t.contains("shale: list"), "{t}");
}

// ---------------------------------------------------------------- the sample thesis of the user guide (#654)

/// The sample thesis of the guide (`docs/userguide/Thesis sample`) copied into a vault of its own, so nothing is written into the repository.
fn guide_sample(tag: &str) -> (Vault, test_dir::TestDir) {
    let dir = test_dir::TestDir::with_name(&format!("guide-sample-{tag}"), "vault");
    std::fs::create_dir_all(dir.join("Thesis sample")).unwrap();
    crate::unpack::copy_folder(&Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/userguide/Thesis sample"), &dir.join("Thesis sample")).unwrap();
    (Vault::open(&dir).unwrap(), dir)
}

// spec: DEV-059, BOOK-024
#[test]
fn dev_059_the_sample_thesis_of_the_guide_exports_as_a_book_without_a_warning() {
    let (v, _dir) = guide_sample("export");
    let opts = ExportOptions { title: true, toc: true, page_numbers: true, ..ExportOptions::for_note() };
    let m = crate::pdf::book_export::export_book_made(&v, Path::new("Thesis sample"), &opts, None).unwrap();
    // no key, label or reference that does not resolve, no second bibliography, no second label
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    let pages = crate::pdf::thesis_tests::drawn_pages(&m.bytes);
    let t = pages.concat();
    for want in [
        // numbers per chapter, captions as the book's properties say (a table above, a figure below), the appendix lettered
        "Table 3.1: Writing speed in both conditions (invented data)",
        "Figure 3.1: Writing speed of each writer in both conditions (invented data)",
        "Table A.1: Writing speed of each writer in words per minute (invented data)",
        "(2.1)",
        "(2.2)",
        // references with their word and number, the chapters' titles from `title:`
        "Chapter 2 describes how the writing speed is measured, with the formulas Equation (2.1) and Equation (2.2).",
        "reports the data in Table 3.1 and Figure 3.1",
        "the appendix, Appendix A, lists the raw numbers",
        "1  Introduction",
        "2  Method",
        "3  Results and discussion",
        // citations as the style writes them, and the bibliography with the cited entries only
        "Knuth (1984) called it literate programming",
        "(Knuth 1984, 97)",
        "(see Ahrens 2017)",
        "(Knuth 1984; Ahrens 2017)",
        "Knuth, Donald E. 1984.",
        "https://daringfireball.net/projects/markdown/",
        // the abbreviations: the long form at the first use, then the short one, and the lists
        "Portable Document Format (PDF) or, for the web, as a page in HyperText Markup Language (HTML)",
        "speed in words per minute (WPM) is",
        "List of Abbreviations",
        "Glossary",
        "a vault is where all these notes live",
    ] {
        assert!(t.contains(want), "{want} is not in {t}");
    }
    // the lists of figures and tables at the markers of the top note, with the floats of all chapters (BOOK-024)
    let figures = &t[t.find("List of Figures").expect("the list of figures")..];
    assert!(figures.contains("Figure 3.1: Writing speed of each writer"), "{figures}");
    let tables = &t[t.find("List of Tables").expect("the list of tables")..];
    assert!(tables.contains("Table 3.1: Writing speed in both conditions") && tables.contains("Table A.1: Writing speed of each writer"), "{tables}");
    assert_eq!(t.matches("Portable Document Format (PDF)").count(), 1, "the long form once: {t}");
    // the front matter comes first with roman page numbers, chapter 1 is page 1, the appendix follows the last chapter
    let page_of = |what: &str| pages.iter().position(|p| p.contains(what)).unwrap_or_else(|| panic!("{what:?} is on no page: {pages:?}"));
    let (summary, declaration, preface, intro, results, appendix, references) = (
        page_of("This sample thesis asks"),
        page_of("I declare that"),
        page_of("This is a complete, very small thesis"),
        page_of("A thesis is a long text"),
        page_of("The difference of the means"),
        page_of("lists the invented writing speeds"),
        page_of("Ahrens, Sönke"),
    );
    assert!(summary < declaration && declaration < preface && preface < intro && intro < results && results < appendix && appendix < references, "{pages:?}");
    assert!(pages[summary].ends_with(&crate::pdf::write::roman(summary + 1)), "{}", pages[summary]);
    assert!(pages[intro].contains("1 / "), "chapter 1 is page 1: {}", pages[intro]);
}

// spec: BOOK-023
#[test]
fn book_023_a_comment_is_in_no_chapter_of_the_book_but_a_percent_sign_in_code_is() {
    let files = [
        ("Book/Book.md", "Intro %%INTROSECRET%% words\n"),
        ("Book/One.md", "# One\n\nFirst %%ONESECRET%% chapter\n\n%%\nBLOCKONE\n%%\n"),
        ("Book/Two.md", "# Two\n\nSecond chapter\n\n`%%CODESPAN%%`\n\n```\n%%CODEFENCE%%\n```\n\n%%TWOSECRET%%\n"),
    ];
    let (v, _d) = vault_with("comments", &files);
    let m = crate::pdf::book_export::export_book_made(&v, Path::new("Book"), &opts(), None).unwrap();
    let t = crate::pdf::thesis_tests::drawn(&m.bytes);
    for gone in ["INTROSECRET", "ONESECRET", "BLOCKONE", "TWOSECRET"] {
        assert!(!t.contains(gone), "{gone} is in the book: {t}");
    }
    for kept in ["Intro", "First", "chapter", "CODESPAN", "CODEFENCE"] {
        assert!(t.contains(kept), "{kept} is not in the book: {t}");
    }
}

// spec: PDF-051
#[test]
fn pdf_051_a_raw_tag_with_an_address_is_not_printed_in_a_chapter_of_the_book_and_the_warning_is_one_line_for_the_note() {
    use crate::markdown::html_out_tests::{KEPT, NOTE, PRIVATE_BITS};
    let files = [("Book/Book.md", "Intro words\n"), ("Book/One.md", NOTE), ("Book/Two.md", "# Two\n\nSecond <mark>markedword</mark> chapter\n")];
    let (v, _d) = vault_with("pdf051", &files);
    // (taking `markdown::export_prep::raw_html_out` out of `book_export::sections` prints every address)
    let m = crate::pdf::book_export::export_book_made(&v, Path::new("Book"), &opts(), None).unwrap();
    let t = crate::pdf::thesis_tests::drawn(&m.bytes);
    for bit in PRIVATE_BITS {
        assert!(!t.contains(bit), "{bit} is in the book: {t}");
    }
    for word in KEPT.iter().chain(&["markedword"]) {
        assert!(t.contains(word), "{word} is not in the book: {t}");
    }
    let said: Vec<&String> = m.warnings.iter().filter(|w| w.contains("not a web address")).collect();
    assert!(said.len() == 1 && said[0].contains("One.md") && said[0].contains("lines 3, 5, 7, 9"), "{:?}", m.warnings);
    assert!(m.warnings.iter().all(|w| !w.contains("Private") && !w.contains("anna")), "{:?}", m.warnings);
}

// spec: EDIT-317
#[test]
fn edit_317_a_book_says_the_doubtful_comments_of_its_chapters_once() {
    let files = [("Book/Book.md", "Intro\n"), ("Book/One.md", "# One\n\nFirst <!-- never closed\n\n%%ONESECRET%% x\n"), ("Book/Two.md", "# Two\n\nSecond chapter\n")];
    let (v, _d) = vault_with("e317", &files);
    let m = crate::pdf::book_export::export_book_made(&v, Path::new("Book"), &opts(), None).unwrap();
    let said: Vec<&String> = m.warnings.iter().filter(|w| w.contains(", line ")).collect();
    assert_eq!(said.len(), 1, "{:?}", m.warnings);
    assert!(said[0].contains("One.md") && said[0].contains("line 3") && said[0].contains("never closed") && !said[0].contains("ONESECRET"), "{said:?}");
    assert!(!crate::pdf::thesis_tests::drawn(&m.bytes).contains("ONESECRET"));
}

// spec: EDIT-316
#[test]
fn edit_316_no_comment_mark_pairs_across_the_notes_of_the_built_in_book() {
    use crate::block_cuts_tests::cross_note::*;
    let files = [("E.md", E), ("E2.md", E2), ("Book/Book.md", "Intro words\n"), ("Book/One.md", HOST_ONE), ("Book/Two.md", HOST_TWO)];
    let (v, _d) = vault_with("e316", &files);
    let m = crate::pdf::book_export::export_book_made(&v, Path::new("Book"), &opts(), None).unwrap();
    let t = crate::pdf::thesis_tests::drawn(&m.bytes);
    check("the built-in book", &|w| t.contains(w), &|w| t.contains(w));
}

// spec: BOOK-024
#[test]
fn book_024_the_built_in_book_lists_the_figures_and_tables_of_all_chapters_at_the_markers() {
    // chapter two holds the markers; its figures and the first and third chapter's are all in the lists
    let two = "# Two {#sec:two}\n\n<!-- shale: list-of-figures -->\n\n<!-- shale: list-of-tables -->\n\n![[plot.png|Second plot]]{#fig:two}\n\n![[plot.png|Another plot]]{#fig:more}\n\nBack to @fig:one and [-@fig:one], as [@a; @b] say.\n";
    let (v, _d) = thesis_book("lists", "", &[("Thesis/Two.md", two)]);
    let opts = ExportOptions { toc: true, toc_break: false, ..thesis_opts() };
    let m = made(&v, &opts);
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    let t = crate::pdf::thesis_tests::drawn(&m.bytes);
    // the headings with their line of the contents, and no marker left
    assert!(t.matches("List of Figures").count() >= 1, "{t}");
    assert!(t.matches("List of Tables").count() >= 1, "{t}");
    assert!(!t.contains("shale: list"), "{t}");
    // one line per float of every chapter, in the reading order, with the number of its chapter
    let list = &t[t.rfind("List of Figures").unwrap()..];
    let at = |s: &str| list.find(s).unwrap_or_else(|| panic!("{s} is not in {list}"));
    assert!(at("Figure 1.1: First plot.") < at("Figure 2.1: Second plot.") && at("Figure 2.1: Second plot.") < at("Figure 2.2: Another plot."), "{list}");
    let tables = &t[t.rfind("List of Tables").unwrap()..];
    assert!(tables.contains("Table 3.1: Runs of the day. ."), "{tables}");
}

// spec: LINK-009
#[test]
fn link_009_a_link_to_a_block_of_a_chapter_goes_to_the_page_where_the_block_is() {
    let filler: String = (1..=120).map(|n| format!("Filler line {n}\n\n")).collect();
    let one = format!("# One\n\n{filler}Target words ^tgt\n");
    let files = [("Book/One.md", one.as_str()), ("Book/Two.md", "# Two\n\nGo to [[One#^tgt|the target]] or [[One|the chapter]].\n")];
    let (v, _d) = vault_with("blocklink", &files);
    let bytes = export_book(&v, Path::new("Book"), &opts(), None).unwrap();
    let (page_ids, targets) = page_ids_and_link_targets(&bytes);
    let streams = page_streams(&bytes);
    let block_page = streams.iter().position(|s| s.contains(&hex("Target"))).unwrap();
    let chapter_page = streams.iter().position(|s| s.contains(&hex("Filler"))).unwrap();
    assert!(block_page > chapter_page, "the block is on a later page than the start of the chapter");
    // the same book with a link to the chapter only has no link to that page
    let plain_files = [("Book/One.md", one.as_str()), ("Book/Two.md", "# Two\n\nGo to [[One|the target]] or [[One|the chapter]].\n")];
    let (v2, _d2) = vault_with("blocklink-plain", &plain_files);
    let (page_ids2, targets2) = page_ids_and_link_targets(&export_book(&v2, Path::new("Book"), &opts(), None).unwrap());
    let to_block_page = |ids: &[usize], t: &[usize]| t.iter().filter(|x| **x == ids[block_page]).count();
    assert_eq!(to_block_page(&page_ids, &targets), to_block_page(&page_ids2, &targets2) + 2, "the two words of the link go to the page of the block");
    assert!(!contents(&bytes).contains(&hex("^tgt")), "the marker is not printed");
}

// spec: EDIT-186, BOOK-011
#[test]
fn edit_186_a_book_prints_the_web_images_of_the_cache_with_the_box_ticked_and_a_failed_one_is_its_link_and_one_warning() {
    let cache = test_dir::TestDir::new("book-web-cache");
    let (hit, miss) = ("https://example.invalid/hit.png", "https://example.invalid/miss.png");
    let _web_dir = crate::web_images::testing::set_job_dir(&cache);
    crate::web_images::testing::cache_picture(&cache, hit);
    let one = format!("# One\n\n![Sea]({hit})\n\n![Gone]({miss})\n");
    let two = format!("# Two\n\nagain ![Sea]({hit}) and ![Gone]({miss})\n");
    let (v, _d) = vault_with("web", &[("B/One.md", &one), ("B/Two.md", &two)]);
    let made = |web_images: bool| export_book_made(&v, Path::new("B"), &ExportOptions { web_images, ..opts() }, None).unwrap();
    let on = made(true);
    assert_eq!(image_sizes(&on.bytes).len(), 2, "the picture is printed in both chapters");
    assert!(contents(&on.bytes).contains(&hex("Gone")), "the failed image is its alt text");
    assert_eq!(on.warnings.iter().filter(|w| w.contains(miss)).count(), 1, "one warning for the address, though two chapters have it: {:?}", on.warnings);
    assert!(!on.warnings.iter().any(|w| w.contains(hit)));
    let off = made(false);
    assert!(image_sizes(&off.bytes).is_empty() && !off.warnings.iter().any(|w| w.contains("could not be included")), "{:?}", off.warnings);
}

// spec: DMS-062
#[test]
fn dms_062_a_paperless_link_is_an_ordinary_web_link_in_the_pdf() {
    let (v, _d) = vault_with(
        "paperless-links",
        &[
            ("Handbook/index.md", "Start with [[Getting started]].\n"),
            ("Handbook/Getting started.md", "# Getting started\n\nOpen [Rechnung](https://paperless.example/documents/7/details) or [Brief](https://paperless.lan/documents/8/details).\n"),
        ],
    );
    let bytes = export_book(&v, Path::new("Handbook"), &opts(), None).unwrap();
    let raw = String::from_utf8_lossy(&bytes);
    assert!(raw.contains("/URI (https://paperless.example/documents/7/details)"), "the link of the base address");
    assert!(raw.contains("/URI (https://paperless.lan/documents/8/details)"), "the link of an alias: no address is rewritten or looked at");
    let c = contents(&bytes);
    assert!(c.contains(&hex("Rechnung")) && c.contains(&hex("Brief")), "the labels are printed");
}

/// The folder of the owner's thesis sample: a book note named like its folder, with two chapters.
const SCHIEFE_EBENE: &[(&str, &str)] = &[
    (
        "Schiefe Ebene/Schiefe Ebene.md",
        "---\nlatex-template: tuda/thesis\ntitle: Die schiefe Ebene\nsubtitle: Ein Versuch\nauthor: Ada Example\nreviewer: Prof. Babbage\ndepartment: phys\nbibliography: refs.bib\norder: [01 Einleitung, 02 Versuch]\n---\n",
    ),
    ("Schiefe Ebene/01 Einleitung.md", "# Einleitung\n\nText.\n"),
    ("Schiefe Ebene/02 Versuch.md", "# Versuch\n\nText.\n"),
    ("Plain.md", "---\nlatex-template: tuda/pub\n---\nA note of the top folder.\n"),
];

// spec: BOOK-030, BOOK-026
#[test]
fn book_030_the_folder_note_that_makes_its_folder_a_book_is_a_book_note_with_the_title_and_the_chapters() {
    let (v, _d) = vault_with("book-note", SCHIEFE_EBENE);
    let note = Path::new("Schiefe Ebene").join("Schiefe Ebene.md");
    let got = book::book_of_note(&v, &note).expect("the note makes its folder a book");
    assert_eq!((got.title.as_str(), got.chapters, got.dir.as_path(), got.note.as_path()), ("Die schiefe Ebene", 2, Path::new("Schiefe Ebene"), note.as_path()));
    // a chapter is no book note, and neither is a note of the top folder that names a template
    assert_eq!(book::book_of_note(&v, &Path::new("Schiefe Ebene").join("01 Einleitung.md")), None);
    assert_eq!(book::book_of_note(&v, Path::new("Plain.md")), None, "the vault's top folder is no book of its own");
}

// spec: BOOK-030, BOOK-002, BOOK-026
#[test]
fn book_030_a_folder_note_without_the_keys_or_a_folder_without_chapters_is_no_book_note() {
    let (v, _d) = vault_with(
        "book-note-not",
        &[
            ("A/A.md", "---\ntitle: Only a title\n---\n"),
            ("A/one.md", "# One\n"),
            ("B/index.md", "---\nbibliography: x.bib\n---\n"),
            ("C/C.md", "---\nthesis-part: abstract\n---\nAbstract.\n"),
            ("C/Other.md", "# Other\n"),
            ("D/not named like its folder.md", "---\nlatex-template: tuda/thesis\n---\n"),
            ("D/one.md", "# One\n"),
            ("E/Main.md", "---\nfolder-note: true\nlatex-template: tuda/thesis\n---\n"),
            ("E/one.md", "# One\n"),
        ],
    );
    let of = |rel: &str| book::book_of_note(&v, Path::new(rel));
    assert_eq!(of("A/A.md"), None, "no key of BOOK-026");
    assert_eq!(of("B/index.md"), None, "a folder with no chapter has no book");
    assert_eq!(of("C/C.md").map(|b| (b.title, b.chapters)), Some(("C".to_string(), 1)), "thesis-part: is a key too, and the title is the folder's name");
    assert_eq!(of("D/not named like its folder.md"), None, "it is not the folder's note (BOOK-002)");
    assert_eq!(of("E/Main.md").map(|b| b.chapters), Some(1), "the folder note of folder-note: true");
}

// spec: BOOK-031, BOOK-026
#[test]
fn book_031_a_chapter_finds_the_book_note_of_the_nearest_folder_above_it() {
    let (v, _d) = vault_with(
        "book-chapter",
        &[
            ("Thesis/Thesis.md", "---\nlatex-template: tuda/thesis\ntitle: The Thesis\nauthor: Ada\n---\n"),
            ("Thesis/One.md", "# One\n"),
            ("Thesis/Part/Two.md", "# Two\n"),
            ("Thesis/Inner/Inner.md", "---\nlatex-template: tuda/pub\n---\n"),
            ("Thesis/Inner/Three.md", "# Three\n"),
            ("Loose/Four.md", "# Four\n"),
            ("Five.md", "# Five\n"),
        ],
    );
    let of = |rel: &str| book::book_of_chapter(&v, Path::new(rel)).map(|b| (b.title, b.note, b.props.iter().any(|(k, _)| k == "author")));
    let thesis = Path::new("Thesis").join("Thesis.md");
    assert_eq!(of("Thesis/One.md"), Some(("The Thesis".to_string(), thesis.clone(), true)));
    assert_eq!(of("Thesis/Part/Two.md").map(|b| b.1), Some(thesis.clone()), "a chapter of a part is the book's too");
    assert_eq!(of("Thesis/Inner/Three.md").map(|b| b.1), Some(Path::new("Thesis").join("Inner").join("Inner.md")), "the nearest book of its own");
    assert_eq!(of("Thesis/Thesis.md"), None, "the book note is no chapter of its own book");
    assert_eq!(of("Loose/Four.md"), None, "a folder whose note is no book note");
    assert_eq!(of("Five.md"), None, "a note of the top folder");
}
