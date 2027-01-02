//! ADDON-036, #1542: what a note that cannot be read may link.

use super::*;
use test_dir::TestDir;

// spec: ADDON-036
#[test]
fn addon_036_a_damaged_target_fits_the_names_it_can_have_been() {
    // the break: answer `false` in `fits`: nothing fits a damaged target
    assert!(fits("plan.pdf", "pl\u{fffd}n.pdf"));
    assert!(fits("plan.pdf", "pla\u{fffd}n.pdf"), "nothing in the place of the mark");
    assert!(fits("m\u{fc}ller.png", "m\u{fffd}ller.png"));
    assert!(fits("plan 2.pdf", "\u{fffd}an\u{fffd}.pdf"));
    // the break: leave out the `ends_with` of the last part (answer `true`): another ending fits
    assert!(!fits("plan.png", "pl\u{fffd}n.pdf"));
    assert!(!fits("map.pdf", "pl\u{fffd}n.pdf"));
}

// spec: ADDON-036
#[test]
fn addon_036_a_link_of_an_unreadable_note_that_does_not_name_the_file_is_followed_and_nothing_is_read_without_one() {
    let dir = TestDir::new("unread-links-resolve");
    std::fs::write(dir.join("Sketch.excalidraw.md"), "---\nexcalidraw-plugin: parsed\n---\n").unwrap();
    std::fs::write(dir.join("Other.pdf"), "other").unwrap();
    // (a link without the `.md` of the drawing: the file's name is not in the bytes)
    std::fs::write(dir.join("Bad.md"), b"# B\xc3\xa4d \xc3\xbc\xc3\xb6 \xff\n\n[[Sketch.excalidraw]]\n").unwrap();
    let vault = Vault::open(&dir).unwrap();
    assert!(vault.notes[Path::new("Bad.md")].unreadable.is_some());
    let mut private = BTreeSet::new();
    add_may_link(&vault, &mut private).unwrap();
    // the break: leave out the call of `add_linked` in `add_may_link`: the set is empty
    assert_eq!(private, BTreeSet::from([PathBuf::from("Sketch.excalidraw.md")]));
    // a vault without such a note: nothing is added
    std::fs::write(dir.join("Bad.md"), "[[Sketch.excalidraw]] Other.pdf\n").unwrap();
    let vault = Vault::open(&dir).unwrap();
    let mut private = BTreeSet::new();
    add_may_link(&vault, &mut private).unwrap();
    // the break: leave `n.unreadable.is_some()` out of the filter: the files of every note are private
    assert!(private.is_empty(), "{private:?}");
}

/// The work of one search for `names` in `text`.
fn steps_of(text: &str, names: &[String]) -> (usize, usize) {
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let before = STEPS.get();
    let found = names_held(&[text.to_string()], &names).len();
    (STEPS.get() - before, found)
}

// spec: SYNC-141
#[test]
fn sync_141_the_texts_are_gone_through_once_for_all_names() {
    let pictures = |n: usize| (1..=n).map(|i| format!("img_{i:04}.png")).collect::<Vec<_>>();
    let text = "see ![[img_0007.png]] and img_1500.png, img_ img_00\n".repeat(50);
    let (few, found_few) = steps_of(&text, &pictures(1000));
    let (many, found_many) = steps_of(&text, &pictures(2000));
    assert_eq!((found_few, found_many), (1, 2));
    // the break: look for each name on its own: twice the names, twice the steps
    assert!(many < few + few / 4, "{few} -> {many}");
    assert!(many <= text.len() * ("img_0001.png".len() + 2), "{many}");
}

// spec: SYNC-141
#[test]
fn sync_141_the_one_pass_finds_what_a_search_for_each_name_finds() {
    let cases: [(&str, &[&str]); 7] = [
        // overlaps, a name inside another and as its beginning, the same name twice, an empty one
        ("ababa.png", &["aba", "bab", "ab", "a", "ababa.png", "baba.png", "aba", "", "abab.png"]),
        ("plan.pdf.bak", &["plan", "plan.pdf", "an.p", "plan.pdf.bak", "plan.pdf.bak2", "lan.pdf"]),
        // the name at the very start and end, and one that is cut off there
        ("x.png and y.png", &["x.png", "y.png", ".png", "y.pngz", "zx.png"]),
        ("M\u{dc}ller.PNG Mu\u{308}ller.pdf", &["m\u{fc}ller.png", "mu\u{308}ller.pdf", "M\u{dc}LLER.PDF", "ller", "mueller.png"]),
        ("see [x](z/my%20plan.pdf) and 100%.txt", &["my plan.pdf", "my%20plan.pdf", "100%.txt", "plan.pdf"]),
        ("\u{fffd}a\0b", &["\u{fffd}a", "a", "b", "ab"]),
        ("", &["a"]),
    ];
    for (text, raw) in cases {
        let note = UnreadNote::of(text.as_bytes());
        let keys: Vec<String> = raw.iter().map(|n| name_key(n)).collect();
        let names: Vec<&str> = keys.iter().map(String::as_str).collect();
        let plain: HashSet<&str> = names.iter().copied().filter(|n| !n.is_empty() && note.held.iter().any(|t| t.contains(n))).collect();
        assert_eq!(names_held(&note.held, &names), plain, "{text:?}");
    }
}
