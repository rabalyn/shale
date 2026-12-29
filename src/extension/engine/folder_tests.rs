//! The input folder of a compile (EXT-223): what is in it, that nothing big is copied, and that nothing leaves it. The cost of the preparation is counted (files linked, files
//! copied, bytes copied), never timed (DEV-130).

use super::folder::{InputFolder, MAX_FILES};
use std::io;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

/// Files `name` of `size` bytes each in `dir`; the paths.
fn pictures(dir: &Path, names: &[&str], size: usize) -> Vec<PathBuf> {
    names
        .iter()
        .map(|name| {
            let path = dir.join(name);
            crate::fsutil::create_new(&path, &vec![b'p'; size]).unwrap();
            path
        })
        .collect()
}

fn listing(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, at: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(at).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                out.push(path.strip_prefix(base).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

// spec: EXT-223
#[test]
fn ext_223_big_pictures_are_hard_linked_and_not_one_byte_is_copied() {
    let dir = TestDir::new("engine-folder-link");
    let sources = pictures(&dir, &["a.png", "b.png", "c.png"], 1 << 20);
    let mut folder = InputFolder::create(&dir.join("data")).unwrap();
    folder.put_text("main.typ", b"#image(\"pics/a.png\")").unwrap();
    for (name, source) in ["a.png", "b.png", "c.png"].iter().zip(&sources) {
        folder.put_file(&format!("pics/{name}"), source).unwrap();
    }
    let prepared = folder.prepared();
    assert_eq!((prepared.linked, prepared.copied, prepared.bytes_copied, prepared.written), (3, 0, 0, 1), "three pictures of a megabyte cost no copy");
    // the files are the same files: the source has a second name now
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(std::fs::metadata(&sources[0]).unwrap().nlink(), 2);
    }
    assert_eq!(listing(&folder.dirs().input()), ["main.typ", "pics/a.png", "pics/b.png", "pics/c.png"]);
    // the folder holds nothing else, and the run folder is removed with it
    let base = folder.dirs().base.clone();
    drop(folder);
    assert!(!base.exists());
    assert!(sources.iter().all(|s| s.is_file()), "the host's own files stay");
}

// spec: EXT-223
#[test]
fn ext_223_a_file_is_copied_only_when_no_link_can_be_made_and_the_copy_is_counted() {
    let dir = TestDir::new("engine-folder-copy");
    let sources = pictures(&dir, &["a.png", "b.png"], 4096);
    let mut folder = InputFolder::create_with(&dir.join("data"), |_, _| Err(io::Error::from(io::ErrorKind::Unsupported))).unwrap();
    folder.put_file("a.png", &sources[0]).unwrap();
    folder.put_file("b.png", &sources[1]).unwrap();
    let prepared = folder.prepared();
    assert_eq!((prepared.linked, prepared.copied, prepared.bytes_copied), (0, 2, 8192));
    assert_eq!(listing(&folder.dirs().input()), ["a.png", "b.png"]);
    assert_eq!(crate::fsutil::read(folder.dirs().input().join("a.png")).unwrap(), vec![b'p'; 4096]);
}

// spec: EXT-223
#[test]
fn ext_223_a_name_that_could_leave_the_folder_is_refused_and_a_name_twice_too() {
    let dir = TestDir::new("engine-folder-names");
    let source = pictures(&dir, &["a.png"], 8).remove(0);
    let mut folder = InputFolder::create(&dir.join("data")).unwrap();
    for bad in ["", "../x", "a/../../x", "/abs", "a//b", "a\\b", "C:x", "a/./b", "a\nb"] {
        assert!(folder.put_text(bad, b"x").is_err(), "{bad:?}");
        assert!(folder.put_file(bad, &source).is_err(), "{bad:?}");
    }
    assert!(folder.put_file("x.png", &dir.join("missing.png")).is_err(), "a file that is not there");
    assert!(folder.put_file("x.png", &dir).is_err(), "a folder is not a file");
    folder.put_file("x.png", &source).unwrap();
    assert!(folder.put_file("x.png", &source).unwrap_err().contains("twice"));
    assert_eq!(folder.prepared().linked, 1);
    assert_eq!(MAX_FILES, 50_000);
}

// spec: EXT-223
#[test]
fn ext_223_a_folder_of_packages_or_fonts_is_placed_file_by_file_and_a_link_in_it_is_refused() {
    let dir = TestDir::new("engine-folder-tree");
    let tree = dir.join("fonts");
    std::fs::create_dir_all(tree.join("serif")).unwrap();
    pictures(&tree, &["a.ttf"], 16);
    pictures(&tree.join("serif"), &["b.ttf", "c.ttf"], 16);
    let mut folder = InputFolder::create(&dir.join("data")).unwrap();
    folder.put_tree("fonts", &tree).unwrap();
    assert_eq!(listing(&folder.dirs().input()), ["fonts/a.ttf", "fonts/serif/b.ttf", "fonts/serif/c.ttf"]);
    assert_eq!((folder.prepared().linked, folder.prepared().copied), (3, 0));
    // a link inside the tree would point out of the folder
    crate::fsutil::must_link(&tree.join("a.ttf"), &tree.join("serif").join("link.ttf"));
    let mut other = InputFolder::create(&dir.join("data")).unwrap();
    assert!(other.put_tree("fonts", &tree).unwrap_err().contains("is a link"));
}

// spec: EXT-223
#[test]
fn ext_223_packages_and_fonts_go_where_the_typst_helper_reads_them_and_fonts_are_capped() {
    let dir = TestDir::new("engine-folder-layout");
    let pkg = dir.join("pkg");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    pictures(&pkg, &["typst.toml", "lib.typ"], 8);
    pictures(&pkg.join("src"), &["more.typ"], 8);
    let fonts = dir.join("fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    let names: Vec<String> = (0..3).map(|i| format!("f{i}.ttf")).collect();
    pictures(&fonts, &names.iter().map(String::as_str).collect::<Vec<_>>(), 8);
    let mut folder = InputFolder::create(&dir.join("data")).unwrap();
    folder.put_text("main.typ", b"x").unwrap();
    folder.put_package("cetz", "0.3.0", &pkg).unwrap();
    for name in &names {
        folder.put_font(name, &fonts.join(name)).unwrap();
    }
    assert_eq!(listing(&folder.dirs().input()), ["fonts/f0.ttf", "fonts/f1.ttf", "fonts/f2.ttf", "main.typ", "packages/preview/cetz/0.3.0/lib.typ", "packages/preview/cetz/0.3.0/src/more.typ", "packages/preview/cetz/0.3.0/typst.toml"]);
    // a package without its manifest, or with a name that is a path, is not placed
    assert!(folder.put_package("cetz", "0.3.1", &fonts).unwrap_err().contains("typst.toml"));
    assert!(folder.put_package("../x", "1", &pkg).is_err() && folder.put_package("cetz", "a/b", &pkg).is_err());
    // the fonts are counted: the 513th is refused
    for i in 0..(super::folder::MAX_FONT_FILES - 3) {
        folder.put_font(&format!("g{i}.ttf"), &fonts.join("f0.ttf")).unwrap();
    }
    assert!(folder.put_font("one-too-many.ttf", &fonts.join("f0.ttf")).unwrap_err().contains("512"));
}

// spec: EXT-223
#[test]
fn ext_223_a_file_the_host_writes_is_new_and_a_file_or_a_link_that_is_there_is_refused() {
    let dir = TestDir::new("engine-folder-text");
    let mut folder = InputFolder::create(&dir.join("data")).unwrap();
    folder.put_text("main.tex", b"one").unwrap();
    assert_eq!(std::fs::read(folder.dirs().input().join("main.tex")).unwrap(), b"one");
    assert!(folder.put_text("main.tex", b"two").is_err(), "a file that is there is not written over");
    assert_eq!(std::fs::read(folder.dirs().input().join("main.tex")).unwrap(), b"one");
    // nothing but the file is left in the folder (no temporary name)
    assert_eq!(listing(&folder.dirs().input()), ["main.tex"]);
}
