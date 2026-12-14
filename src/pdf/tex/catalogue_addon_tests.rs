//! The catalogue as the LaTeX add-on's package data (EXT-272, #1239): the reader of `catalogue.rs` over a package folder made in a temporary
//! folder (a good one, each limit broken, a link, a bad name) and the catalogue with the add-on on, off or without a catalogue. The sets of the
//! package are the ones of this repository (`crates/shale-addon-latex/sets/`); the tests copy one small entry of it as often as they need.
#![cfg(test)]

use super::catalogue::{self, read_for_test};
use crate::extension::package::installer::{shipped_data_name, BundledInstaller, Kind};
use crate::extension::package::target::Target;
use std::path::Path;
use test_dir::TestDir;

/// The entry that the tests copy: small, with a kind, a wrapper and a starter.
const COPIED: &str = "hsh-slides";

fn sets_of_the_repository() -> std::path::PathBuf {
    super::catalogue_tests::fixtures_dir()
}

/// `from` and everything below it, copied to `to`.
fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

/// A package folder at `root`: a copy of [`COPIED`] for each id, with these starters (the real `beamer.md` and tiny files for the others),
/// and the index that lists them in this order.
fn build(root: &Path, entries: &[(&str, &[&str])]) {
    std::fs::create_dir_all(root).unwrap();
    let mut index = String::new();
    for (id, starters) in entries {
        copy_dir(&sets_of_the_repository().join(COPIED), &root.join(id));
        for s in starters.iter().filter(|s| **s != "beamer.md") {
            std::fs::write(root.join(id).join("starters").join(s), "x").unwrap();
        }
        let list = starters.iter().map(|s| format!("{s:?}")).collect::<Vec<_>>().join(", ");
        index.push_str(&format!("[[entries]]\nid = {id:?}\nkinds = [\"beamer\"]\nwrappers = [\"hsh-slides.sty\"]\nstarters = [{list}]\n\n"));
    }
    std::fs::write(root.join("index.toml"), index).unwrap();
}

const ONE: &[&str] = &["beamer.md"];

fn problems_say(problems: &[String], what: &str) -> bool {
    problems.iter().any(|p| p.contains(what))
}

// spec: EXT-272
#[test]
fn ext_272_a_good_package_gives_its_entries_in_the_order_of_its_index() {
    let dir = TestDir::new("catalogue-good");
    build(dir.as_ref(), &[("zeta", ONE), ("alpha", ONE)]);
    let (entries, problems) = read_for_test(&dir);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["zeta", "alpha"], "the order of the index, not of the names");
    let e = &entries[0];
    assert_eq!((e.kinds.len(), e.wrappers.len(), e.starters.len()), (1, 1, 1));
    assert_eq!(e.kinds[0].0, "beamer");
    assert!(!e.wrappers[0].1.is_empty() && !e.starters[0].1.is_empty());
}

// spec: EXT-272
#[test]
fn ext_272_the_package_of_this_repository_reads_without_a_problem() {
    let (entries, problems) = read_for_test(&sets_of_the_repository());
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(entries[0].id, "tuda");
    assert!(entries.len() >= 11);
}

// spec: EXT-272
#[test]
fn ext_272_more_entries_than_the_limit_are_not_read() {
    let dir = TestDir::new("catalogue-count");
    let ids: Vec<String> = (0..65).map(|i| format!("s{i}")).collect();
    let list: Vec<(&str, &[&str])> = ids.iter().map(|i| (i.as_str(), ONE)).collect();
    build(dir.as_ref(), &list);
    let (entries, problems) = read_for_test(&dir);
    assert_eq!(entries.len(), 64);
    assert!(problems_say(&problems, "only the first 64"), "{problems:?}");
}

// spec: EXT-272
#[test]
fn ext_272_a_file_over_the_size_limit_refuses_its_entry_and_the_others_stay() {
    let dir = TestDir::new("catalogue-size");
    build(dir.as_ref(), &[("big", ONE), ("small", ONE)]);
    std::fs::write(dir.join("big").join("kinds").join("beamer.toml"), "x".repeat(256 * 1024 + 1)).unwrap();
    let (entries, problems) = read_for_test(&dir);
    assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["small"]);
    assert!(problems_say(&problems, "big/kinds/beamer.toml") && problems_say(&problems, "256 KB"), "{problems:?}");
}

// spec: EXT-272
#[test]
fn ext_272_the_files_of_a_package_over_the_total_limit_refuse_the_entry_that_goes_over() {
    let dir = TestDir::new("catalogue-total");
    let names: Vec<String> = (0..17).map(|i| format!("s{i}.md")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    build(dir.as_ref(), &[("heavy", &names)]);
    for n in &names {
        std::fs::write(dir.join("heavy").join("starters").join(n), "x".repeat(255 * 1024)).unwrap();
    }
    let (entries, problems) = read_for_test(&dir);
    assert!(entries.is_empty(), "17 files of 255 KB are over 4 MB");
    assert!(problems_say(&problems, "4 MB in all"), "{problems:?}");
}

// spec: EXT-272
#[test]
fn ext_272_more_files_than_the_limit_refuse_the_entries_that_go_over() {
    let dir = TestDir::new("catalogue-files");
    let starters: Vec<String> = (0..64).map(|i| format!("s{i}.md")).collect();
    let starters: Vec<&str> = starters.iter().map(String::as_str).collect();
    let ids: Vec<String> = (1..=9).map(|i| format!("e{i}")).collect();
    let list: Vec<(&str, &[&str])> = ids.iter().map(|i| (i.as_str(), &starters[..])).collect();
    build(dir.as_ref(), &list);
    let (entries, problems) = read_for_test(&dir);
    // the index and 69 files an entry: seven entries are 484 files, the eighth reaches 512 on the way and the ninth has none left
    assert_eq!(entries.len(), 7, "{problems:?}");
    assert_eq!(problems.len(), 2);
    assert!(problems_say(&problems, "at most 512 files"), "{problems:?}");
}

// spec: EXT-272
#[test]
fn ext_272_an_entry_that_lists_too_many_parts_is_refused() {
    let dir = TestDir::new("catalogue-parts");
    let starters: Vec<String> = (0..65).map(|i| format!("s{i}.md")).collect();
    let starters: Vec<&str> = starters.iter().map(String::as_str).collect();
    build(dir.as_ref(), &[("many", &starters), ("fine", ONE)]);
    let (entries, problems) = read_for_test(&dir);
    assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["fine"]);
    assert!(problems_say(&problems, "more than 64 starters"), "{problems:?}");
}

// spec: EXT-272
#[test]
fn ext_272_a_file_that_is_a_folder_or_has_a_nul_or_is_no_text_refuses_its_entry() {
    let dir = TestDir::new("catalogue-plain");
    build(dir.as_ref(), &[("folder", ONE), ("nulbyte", ONE), ("binary", ONE), ("absent", ONE), ("good", ONE)]);
    let kind = |id: &str| dir.join(id).join("kinds").join("beamer.toml");
    std::fs::remove_file(kind("folder")).unwrap();
    std::fs::create_dir(kind("folder")).unwrap();
    std::fs::write(kind("nulbyte"), "name = \"x\"\0").unwrap();
    std::fs::write(kind("binary"), [0xff, 0xfe, 0x00]).unwrap();
    std::fs::remove_file(kind("absent")).unwrap();
    let (entries, problems) = read_for_test(&dir);
    assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["good"]);
    assert_eq!(problems.len(), 4, "{problems:?}");
    assert!(problems_say(&problems, "folder/kinds/beamer.toml is not a plain file") && problems_say(&problems, "has a NUL") && problems_say(&problems, "not UTF-8") && problems_say(&problems, "is missing"), "{problems:?}");
}

// spec: EXT-272
// A symbolic link needs no privilege on Unix only; the folder in the place of a file above covers the same check ("not a plain file") on Windows.
#[cfg(unix)]
#[test]
fn ext_272_a_link_to_a_file_or_to_a_folder_is_not_followed() {
    let dir = TestDir::new("catalogue-link");
    build(dir.as_ref(), &[("file", ONE), ("folder", ONE), ("sub", ONE), ("good", ONE)]);
    let outside = TestDir::new("catalogue-link-outside");
    std::fs::write(outside.join("secret.toml"), "name = \"x\"").unwrap();
    // a file that is a link
    std::fs::remove_file(dir.join("file").join("kinds").join("beamer.toml")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.toml"), dir.join("file").join("kinds").join("beamer.toml")).unwrap();
    // the folder of an entry that is a link
    let real = dir.join("folder");
    let moved = outside.join("moved");
    std::fs::rename(&real, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &real).unwrap();
    // a subfolder of an entry that is a link
    let kinds = dir.join("sub").join("kinds");
    std::fs::rename(&kinds, outside.join("kinds")).unwrap();
    std::os::unix::fs::symlink(outside.join("kinds"), &kinds).unwrap();
    let (entries, problems) = read_for_test(&dir);
    assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["good"], "{problems:?}");
    assert_eq!(problems.len(), 3, "{problems:?}");
}

// spec: EXT-272
#[test]
fn ext_272_a_name_that_is_not_plain_refuses_its_entry() {
    let dir = TestDir::new("catalogue-names");
    build(dir.as_ref(), &[("good", ONE)]);
    let line = |id: &str, kind: &str, wrapper: &str, starter: &str| format!("[[entries]]\nid = {id:?}\nkinds = [{kind:?}]\nwrappers = [{wrapper:?}]\nstarters = [{starter:?}]\n\n");
    let mut index = String::new();
    for (id, kind, wrapper, starter) in [
        ("../good", "beamer", "hsh-slides.sty", "beamer.md"),
        ("good", "../beamer", "hsh-slides.sty", "beamer.md"),
        ("good", "beamer", "tex/../hsh-slides.sty", "beamer.md"),
        ("good", "beamer", "a/b.sty", "beamer.md"),
        ("good", "beamer", ".hidden", "beamer.md"),
        ("good", "beamer", "CON.sty", "beamer.md"),
        ("good", "beamer", "hsh-slides.sty", "a b.md"),
        ("good", "beamer", "hsh-slides.sty", ""),
        ("", "beamer", "hsh-slides.sty", "beamer.md"),
        ("Good Entry", "beamer", "hsh-slides.sty", "beamer.md"),
    ] {
        index.push_str(&line(id, kind, wrapper, starter));
    }
    index.push_str(&line("good", "beamer", "hsh-slides.sty", "beamer.md"));
    std::fs::write(dir.join("index.toml"), index).unwrap();
    let (entries, problems) = read_for_test(&dir);
    assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["good"], "{problems:?}");
    assert_eq!(problems.len(), 10, "{problems:?}");
    assert!(problems.iter().all(|p| p.contains("plain name") || p.contains("no folder")), "{problems:?}");
}

// spec: EXT-272
#[test]
fn ext_272_a_repeated_id_or_a_missing_folder_or_an_entry_that_does_not_parse_refuses_that_entry() {
    let dir = TestDir::new("catalogue-bad-entry");
    build(dir.as_ref(), &[("one", ONE), ("broken", ONE)]);
    std::fs::write(dir.join("broken").join("upstream.toml"), "name = \"x\"\n").unwrap();
    let mut index = std::fs::read_to_string(dir.join("index.toml")).unwrap();
    index.push_str("[[entries]]\nid = \"one\"\n\n[[entries]]\nid = \"nowhere\"\n");
    std::fs::write(dir.join("index.toml"), index).unwrap();
    let (entries, problems) = read_for_test(&dir);
    assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["one"]);
    assert!(problems_say(&problems, "one: the id is listed twice") && problems_say(&problems, "nowhere: there is no folder") && problems_say(&problems, "broken: upstream.toml"), "{problems:?}");
}

// spec: EXT-272
#[test]
fn ext_272_an_index_that_is_missing_or_does_not_read_gives_no_entry_and_no_crash() {
    let dir = TestDir::new("catalogue-index");
    let (entries, problems) = read_for_test(&dir.join("nothing"));
    assert!(entries.is_empty() && problems_say(&problems, "missing"), "{problems:?}");
    let (entries, problems) = read_for_test(&dir);
    assert!(entries.is_empty() && problems_say(&problems, "index.toml is missing"), "{problems:?}");
    for text in ["[[entries]\n", "entries = 5\n", "[[entries]]\nid = \"a\"\nunknown = 1\n"] {
        std::fs::write(dir.join("index.toml"), text).unwrap();
        let (entries, problems) = read_for_test(&dir);
        assert!(entries.is_empty() && problems_say(&problems, "index.toml"), "{text:?}: {problems:?}");
    }
    std::fs::write(dir.join("index.toml"), "x".repeat(256 * 1024 + 1)).unwrap();
    let (entries, problems) = read_for_test(&dir);
    assert!(entries.is_empty() && problems_say(&problems, "256 KB"), "{problems:?}");
}

const MANIFEST: &str = "id = \"latex\"\nversion = \"0.1.0\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.1\"\n";

/// A shipped helper `latex` with this manifest text and, when given, a catalogue built by `build` in its data folder.
fn installer(dir: &TestDir, manifest: &str, entries: Option<&[(&str, &[&str])]>) -> BundledInstaller {
    let target = Target::current().expect("a system with packages");
    std::fs::write(dir.join(target.helper_name("latex")), b"helper").unwrap();
    std::fs::write(dir.join("shale-source-latex.toml"), manifest).unwrap();
    if let Some(entries) = entries {
        build(&dir.join(shipped_data_name("latex", "sets")), entries);
    }
    BundledInstaller::new(Kind::MacBundle, dir.to_path_buf(), "0.1.0", target)
}

/// What the window does every frame: the catalogue is told which add-ons are on, and gets the list of the packages from the app layer (`app/templates.rs`) when that changed.
fn refresh(rig: &BundledInstaller, enabled: &[String]) {
    catalogue::refresh(enabled, || crate::app::templates::packages_of(rig, enabled));
}

fn ids() -> Vec<String> {
    catalogue::entries().iter().map(|e| e.id.clone()).collect()
}

fn on() -> Vec<String> {
    vec!["latex".to_string()]
}

// spec: EXT-272
#[test]
fn ext_272_the_catalogue_is_read_from_the_add_on_while_it_is_on_and_is_empty_while_it_is_off_or_missing() {
    let dir = TestDir::new("catalogue-addon");
    let rig = installer(&dir, &format!("{MANIFEST}[catalogue]\ndir = \"sets\"\n"), Some(&[("alpha", ONE), ("beta", ONE)]));
    refresh(&rig, &on());
    assert_eq!(ids(), ["alpha", "beta"]);
    assert!(catalogue::available() && catalogue::missing_note().is_none());
    assert!(catalogue::entry("alpha").is_some() && catalogue::entry("tuda").is_none(), "only what the add-on's package has");
    let expected: Vec<&str> = {
        let mut all: Vec<&str> = catalogue::entries().iter().flat_map(|e| e.upstream.packages.iter().map(String::as_str)).collect();
        all.sort_unstable();
        all.dedup();
        all
    };
    assert_eq!(catalogue::packages(), expected, "the TeX packages come from the entries of the package");
    assert!(!expected.is_empty(), "the copied entry needs TeX packages");
    // switched off: nothing is offered, nothing crashes, and the page can say where the sets come from
    refresh(&rig, &[]);
    assert!(ids().is_empty() && catalogue::packages().is_empty() && !catalogue::available());
    assert!(catalogue::missing_note().is_some_and(|n| n.contains("LaTeX add-on")));
    assert!(catalogue::entry("alpha").is_none() && catalogue::recognisable().is_empty());
    // switched on again
    refresh(&rig, &on());
    assert_eq!(ids(), ["alpha", "beta"]);
}

// spec: EXT-272
#[test]
fn ext_272_an_add_on_that_is_not_installed_or_has_no_catalogue_offers_none() {
    let dir = TestDir::new("catalogue-none");
    let rig = installer(&dir, MANIFEST, Some(&[("alpha", ONE)]));
    // on, but its manifest has no `[catalogue]`: the folder is not looked at
    refresh(&rig, &on());
    assert!(ids().is_empty() && !catalogue::available());
    // on in the settings but not installed
    refresh(&rig, &["other".to_string()]);
    assert!(ids().is_empty() && !catalogue::available());
}

// spec: EXT-272
#[test]
fn ext_272_a_catalogue_folder_that_is_missing_or_not_a_plain_name_gives_an_empty_catalogue_of_an_add_on_that_offers_one() {
    for (tag, dir_value, build_sets) in [("missing", "sets", false), ("dotdot", "../sets", true), ("upper", "Sets", true)] {
        let dir = TestDir::new(&format!("catalogue-folder-{tag}"));
        let rig = installer(&dir, &format!("{MANIFEST}[catalogue]\ndir = {dir_value:?}\n"), build_sets.then_some(&[("alpha", ONE)][..]));
        refresh(&rig, &on());
        assert!(ids().is_empty(), "{tag}");
        assert!(catalogue::available(), "{tag}: the add-on offers a catalogue, it has no usable one");
    }
}

// spec: EXT-272
#[test]
fn ext_272_a_package_that_is_switched_off_and_on_again_at_the_same_version_is_not_read_or_kept_a_second_time() {
    let dir = TestDir::new("catalogue-toggle");
    let rig = installer(&dir, &format!("{MANIFEST}[catalogue]\ndir = \"sets\"\n"), Some(&[("alpha", ONE), ("beta", ONE)]));
    refresh(&rig, &on());
    let first = catalogue::entries();
    assert_eq!(first.len(), 2);
    let text = first[0].kinds[0].1.as_ptr();
    // the package is taken away from the disk: what was read stays for as long as the program runs, so nothing is read again
    std::fs::remove_dir_all(dir.join(shipped_data_name("latex", "sets"))).unwrap();
    for _ in 0..2 {
        refresh(&rig, &[]);
        assert!(catalogue::entries().is_empty() && !catalogue::available());
        refresh(&rig, &on());
        let again = catalogue::entries();
        assert!(std::ptr::eq(first, again), "the same list of entries, not a copy of it");
        assert!(std::ptr::eq(first[0].kinds[0].1.as_ptr(), text) && std::ptr::eq(&first[1], &again[1]), "the same entries and texts");
        assert!(catalogue::available());
    }
}

// spec: EXT-272
#[test]
fn ext_272_a_list_with_no_package_gives_an_empty_catalogue_that_is_not_available() {
    // a test that never called `refresh` sees the package of this repository ...
    assert!(!catalogue::entries().is_empty() && catalogue::available());
    // ... and the window with no add-on that offers one has none
    catalogue::refresh(&["latex".to_string()], Vec::new);
    assert!(catalogue::entries().is_empty() && catalogue::packages().is_empty() && catalogue::recognisable().is_empty());
    assert!(!catalogue::available() && catalogue::missing_note().is_some());
}
