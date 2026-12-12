//! The Typst `World` over the input folder (TYP-003, EXT-223, EXT-224): the files of a document are the files of the folder (the project),
//! the checked packages of `packages/preview/<name>/<version>/` (TYP-010: the only namespace a document may import from, and the host
//! put them there, the helper fetches nothing) and the fonts of [`crate::fonts`]. Nothing outside the folder is read.
//!
//! After the deadline of the run, or when the run is cancelled, every file and font the compiler asks for is refused, so that a document
//! that keeps loading things stops by itself; one that only computes runs on until the host ends the process (EXT-225).

use crate::folder::{Folder, ReadError};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};

/// The namespace of the packages the host mounts (TYP-010).
const NAMESPACE: &str = "preview";

/// The text of a file or font that is refused after the deadline or a cancel.
pub const STOPPED: &str = "the compile took too long or was stopped";

/// The files of one compile and the fonts, as the compiler asks for them.
pub struct FolderWorld {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    main: FileId,
    folder: Folder,
    today: (i32, u8, u8),
    deadline: Instant,
    cancel: Arc<AtomicBool>,
    /// the files read so far: the compiler asks for a picture or a package file more than once
    cache: Mutex<HashMap<FileId, Bytes>>,
}

/// The id of the file `path` of the project, or none when it is no path Typst accepts.
pub fn project(path: &str) -> Option<FileId> {
    Some(RootedPath::new(VirtualRoot::Project, VirtualPath::new(path).ok()?).intern())
}

impl FolderWorld {
    /// A world over `folder` with `entry` as the main file, the fonts `fonts`, the date `today` (year, month, day) for `datetime.today()`
    /// and the run's `deadline` and `cancel` flag.
    pub fn new(folder: Folder, entry: &str, fonts: Vec<Font>, today: (i32, u8, u8), deadline: Instant, cancel: Arc<AtomicBool>) -> Option<FolderWorld> {
        Some(FolderWorld { library: LazyHash::new(Library::default()), book: LazyHash::new(FontBook::from_fonts(&fonts)), fonts, main: project(entry)?, folder, today, deadline, cancel, cache: Mutex::new(HashMap::new()) })
    }

    /// Whether the run is over: past its deadline or cancelled.
    pub fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed) || Instant::now() >= self.deadline
    }

    /// The name of a file of the project as a relative path with `/`, as the diagnostics give it; none for a file of a package.
    pub fn name(id: FileId) -> Option<String> {
        let path = id.get();
        matches!(path.root(), VirtualRoot::Project).then(|| path.vpath().get_without_slash().to_string())
    }

    /// The path of a file inside the input folder: a file of the project, or of a package of the namespace `preview`.
    fn rel(id: FileId) -> Result<String, FileError> {
        let path = id.get();
        let rest = path.vpath().get_without_slash();
        match path.root() {
            VirtualRoot::Project => Ok(rest.to_string()),
            VirtualRoot::Package(spec) if spec.namespace.as_str() == NAMESPACE => Ok(format!("packages/{NAMESPACE}/{}/{}/{rest}", spec.name, spec.version)),
            VirtualRoot::Package(spec) => Err(FileError::NotFound(format!("{spec:?}").into())),
        }
    }
}

impl World for FolderWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        let bytes = self.file(id)?;
        let text = String::from_utf8(bytes.to_vec()).map_err(|_| FileError::InvalidUtf8)?;
        Ok(Source::new(id, text))
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if self.stopped() {
            return Err(FileError::Other(Some(STOPPED.into())));
        }
        if let Some(bytes) = self.cache.lock().ok().and_then(|c| c.get(&id).cloned()) {
            return Ok(bytes);
        }
        let rel = FolderWorld::rel(id)?;
        let bytes = Bytes::new(self.folder.read(&rel).map_err(|e| match e {
            ReadError::NotFound => FileError::NotFound(rel.clone().into()),
            ReadError::Refused(why) => FileError::Other(Some(why.into())),
        })?);
        if let Ok(mut cache) = self.cache.lock() {
            cache.insert(id, bytes.clone());
        }
        Ok(bytes)
    }

    fn font(&self, index: usize) -> Option<Font> {
        if self.stopped() {
            return None;
        }
        self.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        Datetime::from_ymd(self.today.0, self.today.1, self.today.2)
    }
}
