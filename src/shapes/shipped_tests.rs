//! The check of the shape sets the drawing add-on ships (SHAPE-028): they are read with the real loader, through the sets of the
//! add-on's manifest, and what the loader takes silently (an unknown role or kind) is checked in the raw files.

use super::fit::KINDS;
use super::load::{self, Package};
use super::model::{Catalogue, Set, Way, ROLES};
use super::picture::picture;
use shale_source_protocol::{usable_shape_sets, Manifest};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use test_dir::TestDir;

/// The add-on's folder in this repository.
fn addon_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("crates").join("shale-addon-drawio")
}

/// The sets the manifest names, as the app passes them to the loader, from the folder `shapes`.
fn package(shapes: &Path) -> Package {
    let text = std::fs::read_to_string(addon_dir().join("manifest.toml")).unwrap();
    let manifest: Manifest = toml::from_str(&text).unwrap();
    let (good, refused) = usable_shape_sets(&manifest.shape_sets);
    let sets = good.iter().map(|d| (d.id.clone(), d.name.clone())).collect();
    Package { addon: manifest.id.clone(), dir: Some(shapes.to_path_buf()), sets, refused }
}

/// The catalogue of the sets the add-on ships, for tests of what a person finds in them.
pub fn shipped() -> Catalogue {
    let empty_vault = TestDir::new("shape-shipped-vault");
    load::read(load::scan(&empty_vault, &[package(&addon_dir().join("shapes"))]))
}

/// Every fault of the sets in the folder `shapes`; none when they are fit to ship.
fn faults(shapes: &Path) -> Vec<String> {
    let package = package(shapes);
    let empty_vault = TestDir::new("shape-028-vault");
    let catalogue = load::read(load::scan(&empty_vault, std::slice::from_ref(&package)));
    let mut faults: Vec<String> = catalogue.problems.iter().map(|p| format!("{}: {}", p.file, p.reason)).collect();
    if package.sets.is_empty() {
        faults.push("the manifest names no set".into());
    }
    for (id, _) in &package.sets {
        match catalogue.sets.iter().find(|s| &s.id == id) {
            Some(set) => {
                check_set(set, &mut faults);
                check_raw(&shapes.join(id), id, &mut faults);
            }
            None => faults.push(format!("{id}: the set is not listed")),
        }
    }
    check_released(shapes, &catalogue, &mut faults);
    faults
}

/// Ids, port ids, article numbers and their source, and slots with the boards that fit them.
fn check_set(set: &Set, faults: &mut Vec<String>) {
    let (mut ids, mut articles) = (HashSet::new(), HashSet::new());
    let (mut takes, mut fits) = (BTreeSet::new(), BTreeSet::new());
    for shape in set.families.iter().flat_map(|f| &f.shapes) {
        let at = shape.id.as_str();
        if !ids.insert(shape.id.as_str()) {
            faults.push(format!("{at}: the id is used twice"));
        }
        let mut ports = HashSet::new();
        for port in &shape.ports {
            if !ports.insert(port.id.as_str()) {
                faults.push(format!("{at}: the port id {} is used twice", port.id));
            }
        }
        for variant in &shape.variants {
            if !articles.insert(variant.article.as_str()) {
                faults.push(format!("{at}: the article number {} is used twice", variant.article));
            }
        }
        if !shape.variants.is_empty() && shape.source.is_empty() {
            faults.push(format!("{at}: has an article number and no source"));
        }
        takes.extend(shape.slots.iter().map(|s| s.takes.clone()));
        fits.extend(shape.fits.clone());
    }
    faults.extend(takes.difference(&fits).map(|t| format!("{}: a slot takes {t} and no board fits it", set.id)));
    faults.extend(fits.difference(&takes).map(|f| format!("{}: a board fits {f} and no slot takes it", set.id)));
}

/// The shape files of a set as written: the loader reads an unknown role or kind as something else without a word.
fn check_raw(set: &Path, id: &str, faults: &mut Vec<String>) {
    for family in std::fs::read_dir(set).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()) {
        for file in std::fs::read_dir(&family).unwrap().map(|e| e.unwrap().path()) {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            if name == "family.toml" || !name.ends_with(".toml") {
                continue;
            }
            let at = format!("{id}/{}/{name}", family.file_name().unwrap().to_string_lossy());
            match std::fs::read_to_string(&file).unwrap().parse::<toml::Table>() {
                Ok(table) => check_words(&at, &table, faults),
                Err(_) => faults.push(format!("{at}: is no TOML")),
            }
        }
    }
}

/// Every role, kind, picture and way of one file is a known one.
fn check_words(at: &str, table: &toml::Table, faults: &mut Vec<String>) {
    let mut known = |what: &str, word: Option<&toml::Value>, list: &[&str]| {
        if let Some(word) = word.filter(|w| !w.as_str().is_some_and(|w| list.contains(&w))) {
            faults.push(format!("{at}: unknown {what} {word}"));
        }
    };
    known("role", table.get("role"), &ROLES);
    let list = |t: &toml::Table, key: &str| t.get(key).and_then(toml::Value::as_array).cloned().unwrap_or_default();
    for port in list(table, "ports").iter().filter_map(toml::Value::as_table) {
        known("kind", port.get("kind"), &KINDS);
        for mode in list(port, "modes") {
            known("kind", Some(&mode), &KINDS);
        }
        for with in list(port, "works_with").iter().filter_map(toml::Value::as_table) {
            known("kind", with.get("kind"), &KINDS);
        }
    }
    if table.get("way").is_some_and(|w| w.as_str().and_then(Way::named).is_none()) {
        faults.push(format!("{at}: unknown way"));
    }
    if table.get("picture").is_some_and(|p| !p.as_str().is_some_and(|p| picture(p).name == p)) {
        faults.push(format!("{at}: unknown picture"));
    }
}

/// Every id that was released is still a shape or a former id of one (SHAPE-004). The list says with which release it was written;
/// before the first one it says `none` and holds no id.
fn check_released(shapes: &Path, catalogue: &Catalogue, faults: &mut Vec<String>) {
    let mut known = HashSet::new();
    for set in &catalogue.sets {
        for shape in set.families.iter().flat_map(|f| &f.shapes) {
            known.insert(shape.id.as_str());
            known.extend(shape.aliases.iter().map(String::as_str));
        }
    }
    let Ok(released) = std::fs::read_to_string(shapes.join("released-ids.txt")) else {
        faults.push("released-ids.txt: is missing or cannot be read".into());
        return;
    };
    let with = released.lines().find_map(|l| l.trim().strip_prefix("# released with:")).map(str::trim).filter(|v| !v.is_empty());
    let ids: Vec<&str> = released.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    match with {
        None => faults.push("released-ids.txt: has no `# released with:` line".into()),
        Some("none") if !ids.is_empty() => faults.push("released-ids.txt: holds ids and says it was released with none".into()),
        Some(version) if version != "none" && ids.is_empty() => faults.push(format!("released-ids.txt: says it was released with {version} and holds no id")),
        Some(_) => {}
    }
    for id in ids {
        if !known.contains(id) {
            faults.push(format!("{id}: was released and is no shape or alias now"));
        }
    }
}

// spec: SHAPE-028
#[test]
fn shape_028_every_shipped_set_reads_without_a_fault() {
    let faults = faults(&addon_dir().join("shapes"));
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

/// Copy the shipped sets of `from` into `to`.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(|e| e.unwrap()) {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

// spec: SHAPE-004, SHAPE-028
#[test]
fn shape_028_a_broken_copy_of_a_set_is_reported() {
    let copy_dir = TestDir::new("shape-028-broken");
    copy(&addon_dir().join("shapes"), &copy_dir);
    assert!(faults(&copy_dir).is_empty());
    let port = |id: &str, kind: &str| format!("[[ports]]\nid = \"{id}\"\nkind = \"{kind}\"\ndir = \"in\"\nside = \"left\"\nlabel = \"{id}\"\n");
    let head = |extra: &str| format!("format = 1\nname = \"Broken\"\n{extra}");
    let family = copy_dir.join("it").join("broken");
    std::fs::create_dir_all(&family).unwrap();
    let write = |name: &str, text: String| crate::fsutil::write_atomic(&family.join(name), text.as_bytes()).unwrap();
    let article = "source = \"S\"\n[[variants]]\narticle = \"A-1\"\n";
    write("words.toml", head(&format!("role = \"toaster\"\npicture = \"warp\"\nway = \"sideways\"\n{}modes = [\"warp\"]\n", port("a", "hmdi"))));
    write("one.toml", head(article));
    write("two.toml", head(article));
    write("nosource.toml", head("[[variants]]\narticle = \"A-2\"\n"));
    write("twice.toml", head(&format!("{}{}", port("a", "hdmi"), port("a", "hdmi"))));
    write("frame.toml", head("[[slots]]\nid = \"s\"\nlabel = \"S\"\ntakes = \"nothing-fits\"\n"));
    write("board.toml", head("fits = \"no-slot\"\n"));
    write("alias.toml", head("aliases = [\"it/broken/one\"]\n"));
    crate::fsutil::write_atomic(&copy_dir.join("released-ids.txt"), b"# released with: 1.0.0\nit/broken/one\nit/broken/gone\n").unwrap();
    let found = faults(&copy_dir).join("\n");
    for wanted in [
        "unknown role \"toaster\"",
        "words.toml: unknown picture",
        "words.toml: unknown way",
        "unknown kind \"hmdi\"",
        "unknown kind \"warp\"",
        "the article number A-1 is used twice",
        "broken/nosource.toml: has an article number and no source",
        "broken/twice.toml: ",
        "a slot takes nothing-fits and no board fits it",
        "a board fits no-slot and no slot takes it",
        "the former id it/broken/one is also it/broken/one",
        "it/broken/gone: was released",
    ] {
        assert!(found.contains(wanted), "missing {wanted:?} in:\n{found}");
    }
    assert!(!found.contains("it/broken/one: was released"), "{found}");
    assert!(!found.contains("released-ids.txt"), "{found}");

    // spec: SHAPE-004. The list itself: the faults of `check_released` for each way it can be wrong
    let list = copy_dir.join("released-ids.txt");
    let list_faults = |text: Option<&[u8]>| {
        match text {
            Some(text) => crate::fsutil::write_atomic(&list, text).unwrap(),
            None => std::fs::remove_file(&list).unwrap(),
        }
        let mut found = Vec::new();
        check_released(&copy_dir, &Catalogue { sets: Vec::new(), problems: Vec::new() }, &mut found);
        found.join("\n")
    };
    let unreadable = "released-ids.txt: is missing or cannot be read";
    // the break: in `check_released`, read the list with `unwrap_or_default` again
    assert_eq!(list_faults(None), unreadable);
    assert_eq!(list_faults(Some(&[0xff, 0xfe])), unreadable);
    // the break: take the arm `None =>` of `check_released` out (`Some(_) => {}` becomes `_ => {}`)
    assert_eq!(list_faults(Some(b"# a list\n")), "released-ids.txt: has no `# released with:` line");
    // the break: take the arm of a version without ids out of `check_released`
    assert_eq!(list_faults(Some(b"# released with: 1.0.0\n")), "released-ids.txt: says it was released with 1.0.0 and holds no id");
    // the break: take the arm of `none` with ids out of `check_released`
    let found = list_faults(Some(b"# released with: none\nit/broken/one\n"));
    assert!(found.contains("released-ids.txt: holds ids and says it was released with none"), "{found}");
    assert_eq!(list_faults(Some(b"# released with: none\n")), "");
}

// spec: SHAPE-004
// the break: in `ids_of` of scripts/released-shape-ids.sh, take `&& $3 != "family.toml"` out
#[cfg(target_os = "linux")]
#[test]
fn shape_004_the_ids_a_release_writes_are_the_ids_the_loader_gives() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = root.join("scripts").join("released-shape-ids.sh");
    let out = std::process::Command::new("bash").arg(script).arg("list").current_dir(root).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let written: BTreeSet<String> = String::from_utf8(out.stdout).unwrap().lines().map(str::to_string).collect();
    let loaded: BTreeSet<String> = shipped().sets.iter().flat_map(|s| &s.families).flat_map(|f| &f.shapes).map(|s| s.id.clone()).collect();
    assert!(!loaded.is_empty());
    assert_eq!(written, loaded);
}

/// What a shipped set with article numbers still has to say about its maker (SHAPE-104).
fn maker_faults(set: &Set) -> Vec<String> {
    let shapes = || set.families.iter().flat_map(|f| &f.shapes);
    if shapes().all(|s| s.variants.is_empty()) {
        return Vec::new();
    }
    let mut faults = Vec::new();
    if set.maker.is_empty() || set.maker_url.is_none() {
        faults.push(format!("{}: no maker or no address of the maker", set.id));
    }
    for language in ["en", "de"] {
        if !set.notice.contains_key(language) {
            faults.push(format!("{}: no notice in {language}", set.id));
        }
    }
    faults.extend(shapes().filter(|s| s.source.is_empty()).map(|s| format!("{}: no source", s.id)));
    faults
}

// spec: SHAPE-104
#[test]
fn shape_104_every_shipped_set_with_an_article_number_names_its_maker_and_has_both_notices() {
    let catalogue = shipped();
    assert_eq!(catalogue.sets.iter().flat_map(maker_faults).collect::<Vec<_>>(), Vec::<String>::new());
    let named = catalogue.sets.iter().find(|s| !s.maker.is_empty()).expect("a set of a maker");
    let mut broken = named.clone();
    broken.maker.clear();
    broken.notice.remove("de");
    broken.families[0].shapes[0].source.clear();
    assert_eq!(maker_faults(&broken).len(), 3, "{:?}", maker_faults(&broken));
}

// spec: SHAPE-104
#[test]
fn shape_104_the_notice_file_beside_the_shapes_says_the_same_as_the_set_file() {
    let catalogue = shipped();
    let mut seen = 0;
    for set in catalogue.sets.iter().filter(|s| !s.notice.is_empty()) {
        let file = std::fs::read_to_string(addon_dir().join("shapes").join(&set.id).join("NOTICE")).unwrap();
        let lines: Vec<&str> = file.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(lines, [set.notice["en"].as_str(), set.notice["de"].as_str()], "{}", set.id);
        seen += 1;
    }
    assert!(seen > 0);
}

/// The code and text files below `dir` that name one of `words`, but for those of tests.
fn naming(dir: &Path, words: &[String], found: &mut Vec<PathBuf>, read: &mut usize) {
    for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" {
                naming(&path, words, found, read);
            }
        } else if (name.ends_with(".rs") && !name.ends_with("tests.rs")) || name.ends_with(".ftl") {
            *read += 1;
            let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
            if words.iter().any(|w| text.contains(w)) {
                found.push(path);
            }
        }
    }
}

// spec: SHAPE-104
#[test]
fn shape_104_no_code_and_no_text_of_shale_names_a_maker() {
    let words: Vec<String> = shipped().sets.iter().map(|s| s.maker.to_lowercase()).filter(|m| !m.is_empty()).collect();
    assert!(!words.is_empty());
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut dirs = vec![root.join("src"), root.join("i18n")];
    dirs.extend(std::fs::read_dir(root.join("crates")).unwrap().map(|e| e.unwrap().path().join("src")).filter(|p| p.is_dir()));
    let (mut found, mut read) = (Vec::new(), 0);
    for dir in &dirs {
        naming(dir, &words, &mut found, &mut read);
    }
    assert_eq!(found, Vec::<PathBuf>::new());
    assert!(read > 100, "{read} files read");
}
