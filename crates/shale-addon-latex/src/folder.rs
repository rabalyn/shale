//! The folders of a compile (EXT-276, EXT-277): the read-only input folder the host prepared, the scratch folder the helper works in, and the output
//! folder. The input folder is hostile input: only regular files are copied out of it, nothing through a link.
//!
//! Layout of the input folder (EXT-276): `main.tex`, the pictures, the font files and the `.bib` files at the top level; the folders `tex/` and `logo/` of
//! a template set as `set/tex/` and `set/logo/`; the placeholder logo of a set without one at the top level. TeX searches `set/tex`, `set/logo`, the
//! input folder with all its sub folders, and then its own trees, the order the host's compile had against a set.

use crate::confine::SEARCH_PATH_SEP;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folder of a template set's TeX files in the input folder (EXT-276).
pub const SET_TEX: [&str; 2] = ["set", "tex"];
/// The folder of a template set's logos in the input folder (EXT-276).
pub const SET_LOGO: [&str; 2] = ["set", "logo"];
/// The name of the scratch folder the host makes next to the output folder (EXT-277).
pub const SCRATCH: &str = "scratch";

/// The most bytes of `main.tex` and of one font file that are copied into the scratch folder.
const MAX_COPY: u64 = 256 << 20;
/// The most font files that are copied.
const MAX_FONT_FILES: usize = 64;
/// The extensions of the font files that `\setmainfont{x.otf}[Path=./]` reads from the folder TeX runs in.
const FONT_EXTENSIONS: [&str; 4] = ["otf", "ttf", "ttc", "otc"];

/// A file name that is safe on the command line: no folders, no leading `-` or `\`, and only letters, digits, `_`, `-` and `.`.
pub fn valid_main_name(name: &str) -> bool {
    name.ends_with(".tex") && name.len() > 4 && !name.starts_with(['-', '.']) && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

/// The scratch folder of a compile: the one the request names (`scratch_dir`, EXT-269); without one, the folder `scratch` next to the output folder.
pub fn scratch_dir(named: Option<&str>, out_dir: &Path) -> Option<PathBuf> {
    match named {
        Some(dir) => Some(PathBuf::from(dir)),
        None => Some(out_dir.parent()?.join(SCRATCH)),
    }
}

/// The folders of the search path of TeX: the set's `tex` and `logo` below `in_dir` when they are there, then `in_dir` itself, each with all its sub folders.
pub fn search_folders(in_dir: &Path) -> Vec<PathBuf> {
    let is_dir = |p: &PathBuf| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let set: Vec<PathBuf> = [SET_TEX, SET_LOGO].iter().map(|parts| parts.iter().fold(in_dir.to_path_buf(), |p, part| p.join(part))).filter(is_dir).collect();
    set.into_iter().chain(std::iter::once(in_dir.to_path_buf())).collect()
}

/// `TEXINPUTS` (EXT-276): [`search_folders`] with their sub folders, then TeX's own (the empty last entry stands for the default path).
pub fn tex_inputs(in_dir: &Path) -> Result<OsString, String> {
    search_path(&search_folders(in_dir), SEARCH_PATH_SEP)
}

/// `BIBINPUTS`: the input folder with its sub folders, then TeX's own.
pub fn bib_inputs(in_dir: &Path) -> Result<OsString, String> {
    search_path(&[in_dir.to_path_buf()], SEARCH_PATH_SEP)
}

/// The folders joined with `sep`, each with `//` for its sub folders. A folder with the separator in its name is refused: kpathsea splits at every
/// separator and knows no quoting (`std::env::join_paths` quotes such a folder on Windows, which TeX does not read).
pub fn search_path(dirs: &[PathBuf], sep: char) -> Result<OsString, String> {
    let mut v = OsString::new();
    for d in dirs {
        if d.to_string_lossy().contains(sep) {
            return Err(format!("the input folder has a {sep:?} in its name, which cannot be used in a search path"));
        }
        v.push(d.as_os_str());
        v.push("//");
        v.push(sep.to_string());
    }
    Ok(v)
}

/// A regular file of `dir` (no link) of at most [`MAX_COPY`] bytes: its path.
fn regular(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let path = dir.join(name);
    match std::fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() && m.len() <= MAX_COPY => Ok(path),
        Ok(m) if m.is_file() => Err(format!("{name} is larger than {} MiB", MAX_COPY >> 20)),
        Ok(_) => Err(format!("{name} is no plain file of the input folder")),
        Err(_) => Err(format!("{name} is not in the input folder")),
    }
}

/// Copy `from` to the new file `to` (never through an existing file).
fn copy_new(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    let mut target = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    std::io::copy(&mut source, &mut target)?;
    Ok(())
}

/// Make the scratch folder and put into it what TeX reads from its working directory: `main_tex` and the font files of the top level of the input
/// folder (the lines of `font_overrides` say `Path=./`). The scratch folder is the compile's own: one that has a file of that name already is refused.
pub fn stage(in_dir: &Path, main_tex: &str, scratch: &Path) -> Result<(), String> {
    let source = regular(in_dir, main_tex)?;
    std::fs::create_dir_all(scratch).map_err(|e| format!("the scratch folder could not be made ({e})"))?;
    copy_new(&source, &scratch.join(main_tex)).map_err(|e| format!("{main_tex} could not be copied into the scratch folder ({e})"))?;
    let mut fonts: Vec<String> = std::fs::read_dir(in_dir)
        .map_err(|e| format!("the input folder could not be read ({e})"))?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.rsplit_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && FONT_EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(ext))))
        .collect();
    fonts.sort();
    for name in fonts.iter().take(MAX_FONT_FILES) {
        if name.starts_with(['-', '.']) || name.chars().any(char::is_control) {
            continue;
        }
        if let Ok(path) = regular(in_dir, name) {
            copy_new(&path, &scratch.join(name)).map_err(|e| format!("the font file {name} could not be copied into the scratch folder ({e})"))?;
        }
    }
    Ok(())
}
