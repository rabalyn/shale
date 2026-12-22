//! The input folder of one compile (EXT-223, ADR-0073 decision 2): `<data>/shale/engines/<run>/in` is what the helper may read, `<data>/shale/engines/<run>/out` is the only place it
//! writes. The folder holds what the caller puts in and **nothing else**: `main.typ`, `refs.bib`, the pictures, the checked packages and the fonts. A file that is already a
//! host file is **hard-linked**, never copied; a copy is made only where a link cannot be (another volume, a system without links), and the count of both is kept so that a test
//! can say that a set of big pictures cost no copy ([`Prepared`]).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The most files one input folder may hold (a thesis has hundreds of pictures, a package dozens of files); more is a runaway caller.
pub const MAX_FILES: usize = 50_000;
/// The most font files of `fonts/` the Typst helper reads.
pub const MAX_FONT_FILES: usize = 512;
/// The deepest folder `put_tree` follows.
const MAX_DEPTH: usize = 16;
/// The longest relative path of a file of the folder, in bytes.
const MAX_REL: usize = 512;

/// The folders of one run: `base` is below the host's own data folder (never below the helper's data folder, which it may write to), with `in` and `out` inside.
#[derive(Clone, Debug)]
pub struct RunDirs {
    pub base: PathBuf,
}

impl RunDirs {
    /// The folders of a new run below `data_root` (`userdirs::data_dir()`), named by a run id that is not used twice.
    pub fn new(data_root: &Path) -> (String, RunDirs) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let run = format!("c{}-{}", crate::time::now(), NEXT.fetch_add(1, Ordering::Relaxed));
        (run.clone(), RunDirs { base: data_root.join("shale").join("engines").join(&run) })
    }

    /// The read-only folder of the helper.
    pub fn input(&self) -> PathBuf {
        self.base.join("in")
    }

    /// The folder the helper writes `out.pdf` to.
    pub fn output(&self) -> PathBuf {
        self.base.join("out")
    }

    /// The writable scratch folder of a `latex` compile (EXT-269), next to the other two: the aux files, the log, the reruns and the copy of the font cache.
    pub fn scratch(&self) -> PathBuf {
        self.base.join("scratch")
    }
}

/// What the preparation of a folder did, counted (EXT-223).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Prepared {
    /// Files placed by a hard link: no byte was copied.
    pub linked: usize,
    /// Files copied because no link could be made.
    pub copied: usize,
    /// The bytes of the copied files.
    pub bytes_copied: u64,
    /// Files the host wrote itself (`main.typ`, `refs.bib`).
    pub written: usize,
}

impl Prepared {
    fn files(&self) -> usize {
        self.linked + self.copied + self.written
    }
}

/// Makes a hard link `link` to `target`; replaceable in a test.
type Linker = fn(&Path, &Path) -> io::Result<()>;

fn hard_link(target: &Path, link: &Path) -> io::Result<()> {
    fs::hard_link(target, link)
}

/// The input folder of one compile, being filled. It removes the whole run folder when it is dropped (the compile drops it when the run ends, whatever the outcome: EXT-225,
/// EXT-226), so a caller that fails before the compile leaves nothing behind.
pub struct InputFolder {
    run: String,
    dirs: RunDirs,
    prepared: Prepared,
    linker: Linker,
    fonts: usize,
    scratch: bool,
}

impl InputFolder {
    /// A new, empty input folder (and the folder of the output) below `data_root`.
    pub fn create(data_root: &Path) -> io::Result<InputFolder> {
        let (run, dirs) = RunDirs::new(data_root);
        for dir in [dirs.input(), dirs.output()] {
            fs::create_dir_all(&dir).map_err(|e| io::Error::new(e.kind(), format!("{} could not be made ({e})", dir.display())))?;
        }
        Ok(InputFolder { run, dirs, prepared: Prepared::default(), linker: hard_link, fonts: 0, scratch: false })
    }

    /// This folder with the writable scratch folder of a `latex` compile (EXT-269) made next to the input and output folders; it is removed with them. When it cannot be made the
    /// whole run folder is removed.
    pub fn with_scratch(mut self) -> io::Result<InputFolder> {
        let dir = self.dirs.scratch();
        fs::create_dir_all(&dir).map_err(|e| io::Error::new(e.kind(), format!("{} could not be made ({e})", dir.display())))?;
        self.scratch = true;
        Ok(self)
    }

    /// The scratch folder of this run, when it has one (a `latex` compile).
    pub fn scratch(&self) -> Option<PathBuf> {
        self.scratch.then(|| self.dirs.scratch())
    }

    /// The same, with `linker` making the links: a test of the copy fallback and of a volume that does not link.
    #[cfg(test)]
    pub(crate) fn create_with(data_root: &Path, linker: Linker) -> io::Result<InputFolder> {
        let mut folder = InputFolder::create(data_root)?;
        folder.linker = linker;
        Ok(folder)
    }

    pub fn run(&self) -> &str {
        &self.run
    }

    pub fn dirs(&self) -> &RunDirs {
        &self.dirs
    }

    pub fn prepared(&self) -> Prepared {
        self.prepared
    }

    /// The path of `rel` below the input folder, with its folders made; a name that could leave the folder is refused.
    fn place(&self, rel: &str) -> Result<PathBuf, String> {
        let bad = rel.is_empty() || rel.len() > MAX_REL || rel.starts_with('/') || rel.contains(['\\', ':']) || rel.chars().any(char::is_control) || rel.split('/').any(|p| p.is_empty() || p == "." || p == "..");
        if bad {
            return Err(format!("{rel:?} is not a path inside the folder"));
        }
        if self.prepared.files() >= MAX_FILES {
            return Err(format!("the folder would hold more than {MAX_FILES} files"));
        }
        let path = rel.split('/').fold(self.dirs.input(), |p, part| p.join(part));
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{} could not be made ({e})", parent.display()))?;
        }
        Ok(path)
    }

    /// A file the host writes itself: `main.typ`, `refs.bib`.
    pub fn put_text(&mut self, rel: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.place(rel)?;
        // (the folder is the run's own and goes with it: the file appears whole or not at all, a file that is there is refused, but there is no sync of the
        // file and its folder, which a durable write costs at every compile)
        crate::fsutil::create_new_scratch(&path, bytes).map_err(|e| format!("{rel}: {e}"))?;
        self.prepared.written += 1;
        Ok(())
    }

    /// Empties the input folder for another try (DATA-040): what a try that read the vault in the middle of a change left there is gone.
    pub fn clear(&mut self) -> Result<(), String> {
        let dir = self.dirs.input();
        let empty = || -> io::Result<()> {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                if entry.file_type()?.is_dir() {
                    fs::remove_dir_all(entry.path())?;
                } else {
                    fs::remove_file(entry.path())?;
                }
            }
            Ok(())
        };
        empty().map_err(|e| format!("{} could not be emptied ({e})", dir.display()))?;
        (self.prepared, self.fonts) = (Prepared::default(), 0);
        Ok(())
    }

    /// The host file `source` as `rel`: a hard link, or a copy when no link can be made. A symbolic link in the way is followed to the file it names, so the helper never
    /// gets a link that points out of the folder.
    pub fn put_file(&mut self, rel: &str, source: &Path) -> Result<(), String> {
        let real = fs::canonicalize(source).map_err(|e| format!("{} could not be read ({e})", source.display()))?;
        if !fs::metadata(&real).is_ok_and(|m| m.is_file()) {
            return Err(format!("{} is not a file", source.display()));
        }
        let path = self.place(rel)?;
        match (self.linker)(&real, &path) {
            Ok(()) => self.prepared.linked += 1,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(format!("{rel} is in the folder twice")),
            Err(_) => {
                crate::fsutil::copy_new(&real, &path).map_err(|e| e.to_string())?;
                self.prepared.copied += 1;
                self.prepared.bytes_copied += fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            }
        }
        Ok(())
    }

    /// The folder `source` as `rel` (the checked packages, the fonts the person chose): every file of it by [`InputFolder::put_file`]. A link inside it is refused, as is a
    /// folder deeper than 16 levels.
    pub fn put_tree(&mut self, rel: &str, source: &Path) -> Result<(), String> {
        self.walk(rel, source, 0)
    }

    /// A checked Typst package `name` at `version` (from the packages folder of the host, where its SHA-256 was checked, TYP-010) as
    /// `packages/preview/<name>/<version>/…`: the layout the Typst helper reads, with `typst.toml` and `lib.typ` at its top.
    pub fn put_package(&mut self, name: &str, version: &str, source: &Path) -> Result<(), String> {
        let plain = |s: &str| !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')) && s != "." && s != "..";
        if !plain(name) || !plain(version) {
            return Err(format!("{name:?} {version:?} is not a package name and version"));
        }
        for needed in ["typst.toml", "lib.typ"] {
            if !source.join(needed).is_file() {
                return Err(format!("the package {name} {version} has no {needed}"));
            }
        }
        self.put_tree(&format!("packages/preview/{name}/{version}"), source)
    }

    /// A font file the person chose, as `fonts/<name>`: the helper tries these before the fonts it brings (at most [`MAX_FONT_FILES`] files in all).
    pub fn put_font(&mut self, name: &str, source: &Path) -> Result<(), String> {
        if self.fonts >= MAX_FONT_FILES {
            return Err(format!("more than {MAX_FONT_FILES} font files"));
        }
        self.put_file(&format!("fonts/{name}"), source)?;
        self.fonts += 1;
        Ok(())
    }

    fn walk(&mut self, rel: &str, dir: &Path, depth: usize) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err(format!("{} is nested deeper than {MAX_DEPTH} folders", dir.display()));
        }
        let mut entries = fs::read_dir(dir).map_err(|e| format!("{} could not be read ({e})", dir.display()))?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let child = format!("{rel}/{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_symlink() {
                return Err(format!("{} is a link", entry.path().display()));
            } else if kind.is_dir() {
                self.walk(&child, &entry.path(), depth + 1)?;
            } else {
                self.put_file(&child, &entry.path())?;
            }
        }
        Ok(())
    }
}

impl Drop for InputFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dirs.base);
    }
}

/// What the sandbox of an engine is made of (EXT-224): the helper reads the input folder, reads and writes the output folder, and has no network and no program. The manifest's
/// own capabilities do not widen it: an engine is a pure function.
pub struct Confinement {
    pub capabilities: shale_source_protocol::Capabilities,
    pub read: Vec<PathBuf>,
    pub write: Vec<PathBuf>,
}

impl Confinement {
    pub fn of(dirs: &RunDirs) -> Confinement {
        Confinement { capabilities: shale_source_protocol::Capabilities::default(), read: vec![dirs.input()], write: vec![dirs.output()] }
    }

    /// The sandbox of a `latex` engine (EXT-269): as [`Confinement::of`], and the helper also writes the scratch folder and reads `tex` (the TeX program folder and the TeX trees,
    /// read-only, from [`crate::pdf::tex::confine::engine_read`]). The capabilities stay empty: `programs` of the manifest means these read paths and nothing else (EXT-267), and the
    /// network stays off.
    pub fn latex(dirs: &RunDirs, tex: Vec<PathBuf>) -> Confinement {
        let mut c = Confinement::of(dirs);
        c.read.extend(tex);
        c.write.push(dirs.scratch());
        c
    }
}
