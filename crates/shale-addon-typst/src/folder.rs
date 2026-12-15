//! The input folder as hostile input (EXT-223, EXT-224): the helper reads files of this one folder and nothing else. A name is a relative
//! path of plain parts with `/` between them (no `..`, no drive, no control character), a file is a regular file (never a link) whose real
//! place is inside the folder, and a file is read only up to a bound.

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The largest file the helper reads: the 1 GiB ceiling of a result file is also what an input may be.
pub const MAX_FILE_BYTES: u64 = 1 << 30;

/// Why a file of the folder was not read.
#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    /// There is no such file.
    NotFound,
    /// The name or the file is not one the helper reads, or reading failed; the text says why.
    Refused(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::NotFound => f.write_str("file not found"),
            ReadError::Refused(why) => f.write_str(why),
        }
    }
}

/// The input folder, as its real path.
#[derive(Debug, Clone)]
pub struct Folder {
    root: PathBuf,
}

/// Whether `rel` is a relative path of plain parts: `a/b.txt`, not `../a`, `/a`, `a//b`, `a\b`, `c:` or a name with a control character.
pub fn plain_relative(rel: &str) -> bool {
    !rel.is_empty() && rel.split('/').all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', ':']) && !part.chars().any(char::is_control))
}

impl Folder {
    /// Opens the folder at `dir`: it has to exist and be a folder.
    pub fn open(dir: &str) -> Result<Folder, String> {
        let root = fs::canonicalize(dir).map_err(|e| format!("the input folder cannot be opened ({e})"))?;
        if !root.is_dir() {
            return Err("the input folder is not a folder".to_string());
        }
        Ok(Folder { root })
    }

    /// The real path of the folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The path of `rel` inside the folder; a name that is not plain is refused before the file system is asked.
    fn path_of(&self, rel: &str) -> Result<PathBuf, ReadError> {
        if !plain_relative(rel) {
            return Err(ReadError::Refused(format!("{rel:?} is not a plain path inside the input folder")));
        }
        Ok(rel.split('/').fold(self.root.clone(), |path, part| path.join(part)))
    }

    /// The bytes of the file `rel`: a regular file that is no link, really inside the folder, at most [`MAX_FILE_BYTES`].
    pub fn read(&self, rel: &str) -> Result<Vec<u8>, ReadError> {
        let path = self.path_of(rel)?;
        let meta = fs::symlink_metadata(&path).map_err(|e| if e.kind() == ErrorKind::NotFound { ReadError::NotFound } else { ReadError::Refused(e.to_string()) })?;
        if !meta.is_file() {
            return Err(ReadError::Refused(format!("{rel:?} is not a regular file (a link or a folder is not read)")));
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err(ReadError::Refused(format!("{rel:?} is larger than {MAX_FILE_BYTES} bytes")));
        }
        // a folder of the path may be a link: the real place has to be inside the folder as well
        let real = fs::canonicalize(&path).map_err(|e| ReadError::Refused(e.to_string()))?;
        if !real.starts_with(&self.root) {
            return Err(ReadError::Refused(format!("{rel:?} is outside the input folder")));
        }
        shale_fsio::read(&path).map_err(|e| ReadError::Refused(e.to_string()))
    }

    /// The names of the regular files directly in the folder `rel` (no links), sorted, as relative paths; none when it is not there.
    pub fn list(&self, rel: &str) -> Vec<String> {
        let Ok(dir) = self.path_of(rel) else { return Vec::new() };
        // a folder that is a link to a place outside lists nothing
        if !fs::canonicalize(&dir).is_ok_and(|real| real.starts_with(&self.root)) {
            return Vec::new();
        }
        let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
        let mut names: Vec<String> =
            entries.filter_map(Result::ok).filter(|e| e.file_type().is_ok_and(|t| t.is_file())).filter_map(|e| e.file_name().into_string().ok()).filter(|name| plain_relative(name)).map(|name| format!("{rel}/{name}")).collect();
        names.sort();
        names
    }
}
