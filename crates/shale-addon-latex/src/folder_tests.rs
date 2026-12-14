//! The folders of a compile (EXT-276, EXT-277, SEC-037): the layout of the input folder and the search paths TeX gets from it, the staging into the scratch
//! folder, and the scratch folder of a request.

use crate::confine::SEARCH_PATH_SEP;
use crate::folder::*;
use std::path::PathBuf;
use test_dir::TestDir;

/// The folder `dir` as TeX is told to search it: with its sub folders.
fn deep(dir: &std::path::Path) -> PathBuf {
    PathBuf::from(format!("{}//", dir.display()))
}

// spec: EXT-276
#[test]
fn ext_276_the_set_folders_come_first_then_the_input_folder_then_tex_s_own() {
    let d = TestDir::new("latex-layout");
    let input = d.join("in");
    for sub in [["set", "tex"], ["set", "logo"]] {
        std::fs::create_dir_all(sub.iter().fold(input.clone(), |p, s| p.join(s))).unwrap();
    }
    let parts: Vec<PathBuf> = std::env::split_paths(&tex_inputs(&input).unwrap()).collect();
    assert_eq!(parts, [deep(&input.join("set").join("tex")), deep(&input.join("set").join("logo")), deep(&input), PathBuf::new()], "the empty last entry is TeX's own path");
    let bib: Vec<PathBuf> = std::env::split_paths(&bib_inputs(&input).unwrap()).collect();
    assert_eq!(bib, [deep(&input), PathBuf::new()]);
}

// spec: EXT-276
#[test]
fn ext_276_a_set_folder_that_is_not_there_or_is_a_file_is_left_out() {
    let d = TestDir::new("latex-layout-none");
    let input = d.join("in");
    std::fs::create_dir_all(input.join("set")).unwrap();
    std::fs::write(input.join("set").join("tex"), "a file").unwrap();
    std::fs::create_dir_all(input.join("set").join("logo")).unwrap();
    let parts: Vec<PathBuf> = std::env::split_paths(&tex_inputs(&input).unwrap()).collect();
    assert_eq!(parts, [deep(&input.join("set").join("logo")), deep(&input), PathBuf::new()]);
    let bare = d.join("bare");
    std::fs::create_dir_all(&bare).unwrap();
    assert_eq!(std::env::split_paths(&tex_inputs(&bare).unwrap()).count(), 2);
}

// spec: EXT-276
#[test]
fn ext_276_the_separator_is_the_one_of_the_system_and_a_folder_with_it_is_refused() {
    assert_eq!(SEARCH_PATH_SEP, if cfg!(windows) { ';' } else { ':' });
    assert_eq!(search_path(&[PathBuf::from("/t/one"), PathBuf::from("/t/a;b")], ':').unwrap(), "/t/one//:/t/a;b//:");
    assert!(search_path(&[PathBuf::from("/t/a:b")], ':').is_err());
    assert_eq!(search_path(&[PathBuf::from(r"C:\t\one"), PathBuf::from(r"D:\two")], ';').unwrap(), r"C:\t\one//;D:\two//;");
    assert!(search_path(&[PathBuf::from(r"C:\t\a;b")], ';').is_err(), "kpathsea knows no quoting");
    assert_eq!(search_path(&[], ';').unwrap(), "", "only TeX's own path");
}

// spec: EXT-277, TEX-004
#[test]
fn ext_277_the_main_file_name_cannot_be_a_command() {
    for ok in ["main.tex", "a_b-1.tex", "Thesis.2.tex"] {
        assert!(valid_main_name(ok), "{ok}");
    }
    for bad in [".tex", "-x.tex", "\\input{x}.tex", "a b.tex", "../a.tex", "a/b.tex", "a.sty", "a;b.tex", "$(x).tex", ".hidden.tex", ""] {
        assert!(!valid_main_name(bad), "{bad:?}");
    }
}

// spec: EXT-277
#[test]
fn ext_277_the_scratch_folder_is_the_named_one_or_the_one_next_to_the_output_folder() {
    let out = std::path::Path::new("/run/one/out");
    assert_eq!(scratch_dir(Some("/somewhere/else"), out), Some(PathBuf::from("/somewhere/else")));
    assert_eq!(scratch_dir(None, out), Some(out.parent().unwrap().join("scratch")));
    assert_eq!(scratch_dir(None, std::path::Path::new("")), None);
}

// spec: EXT-277
#[test]
fn ext_277_main_tex_and_the_font_files_are_copied_into_the_scratch_folder_and_nothing_else() {
    let d = TestDir::new("latex-stage");
    let input = d.join("in");
    std::fs::create_dir_all(input.join("set").join("tex")).unwrap();
    for (name, text) in [("main.tex", "doc"), ("Font.otf", "o"), ("Other.TTF", "t"), ("pic.png", "p"), ("lit.bib", "b"), ("-x.otf", "no")] {
        std::fs::write(input.join(name), text).unwrap();
    }
    let scratch = d.join("scratch");
    stage(&input, "main.tex", &scratch).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&scratch).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["Font.otf", "Other.TTF", "main.tex"]);
    assert_eq!(std::fs::read_to_string(scratch.join("main.tex")).unwrap(), "doc");
    // a second staging into the same folder is refused: the scratch folder is the compile's own
    assert!(stage(&input, "main.tex", &scratch).is_err());
}

// spec: EXT-277
#[test]
fn ext_277_a_missing_main_file_or_a_folder_in_its_place_is_refused() {
    let d = TestDir::new("latex-stage-bad");
    let input = d.join("in");
    std::fs::create_dir_all(input.join("main.tex")).unwrap();
    assert!(stage(&input, "main.tex", &d.join("s1")).unwrap_err().contains("no plain file"));
    assert!(stage(&input, "other.tex", &d.join("s2")).unwrap_err().contains("not in the input folder"));
    assert!(!d.join("s1").exists() && !d.join("s2").exists(), "nothing is made for a request that is refused");
}

// spec: EXT-277
#[cfg(unix)]
#[test]
fn ext_277_a_link_in_the_input_folder_is_not_followed() {
    let d = TestDir::new("latex-stage-link");
    let input = d.join("in");
    std::fs::create_dir_all(&input).unwrap();
    std::fs::write(d.join("secret.tex"), "secret").unwrap();
    std::os::unix::fs::symlink(d.join("secret.tex"), input.join("main.tex")).unwrap();
    assert!(stage(&input, "main.tex", &d.join("scratch")).is_err());
    assert_eq!(std::fs::read_to_string(d.join("secret.tex")).unwrap(), "secret");
}
