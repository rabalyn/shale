//! Compile Typst source to a PDF inside the process (TYP-003, ADR-0053, #705): the `typst` library
//! with a [`World`] that holds its files in memory (the document, the template, the `.bib`, the
//! pictures) and the fonts of `fonts` (those the export chose and the few Shale bundles). No file of the machine is read and no process is started. Packages of Typst Universe are not fetched: a
//! file in a `@preview/…` package is "not found" (the report says how a real engine would get them).

use super::packages::Store;
use crate::busy::Cancel;
use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration as Wall, Instant};
use typst::diag::{FileError, FileResult, Severity};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;

/// The longest a compile may take before the export stops waiting for it and fails (SEC-082).
pub const COMPILE_LIMIT: Wall = Wall::from_secs(60);

/// How often the wait looks at the cancel flag.
const POLL: Wall = Wall::from_millis(100);

/// What a compile gives back.
pub struct Compiled {
    pub pdf: Vec<u8>,
    pub pages: usize,
    pub warnings: Vec<String>,
}

/// The files of one compile and the fonts, as the compiler asks for them.
struct Shale {
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    fonts: Vec<Font>,
    main: FileId,
    files: HashMap<String, Vec<u8>>,
    today: (i32, u8, u8),
    /// the packages of Typst Universe that are installed (TYP-010): the only ones a document may import
    store: Option<Store>,
    /// when the compile has to be over: after it, every file and font the compiler asks for is refused, so that a document that keeps
    /// loading things stops by itself (SEC-082)
    deadline: Instant,
}

fn project(path: &str) -> Option<FileId> {
    Some(RootedPath::new(VirtualRoot::Project, VirtualPath::new(path).ok()?).intern())
}

impl Shale {
    fn new(main: &str, source: String, mut files: HashMap<String, Vec<u8>>, chosen: &[Vec<u8>], store: Option<&Store>, deadline: Instant) -> Option<Shale> {
        // the fonts the export chose first (TYP-008), then the few Shale bundles
        let fonts: Vec<Font> = chosen.iter().flat_map(|data| Font::iter(Bytes::new(data.clone()))).chain(super::fonts::bundled().into_iter().flat_map(|data| Font::iter(Bytes::new(data)))).collect();
        files.insert(main.to_string(), source.into_bytes());
        let (y, m, d) = crate::time::civil_from_days(crate::time::today());
        Some(Shale { library: LazyHash::new(Library::default()), book: LazyHash::new(FontBook::from_fonts(&fonts)), fonts, main: project(main)?, files, today: (y, m as u8, d as u8), store: store.cloned(), deadline })
    }

    fn name(id: FileId) -> Option<String> {
        let path = id.get();
        matches!(path.root(), VirtualRoot::Project).then(|| path.vpath().get_without_slash().to_string())
    }
}

impl World for Shale {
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
        if Instant::now() >= self.deadline {
            return Err(FileError::Other(Some("the export took too long and was stopped".into())));
        }
        let path = id.get();
        if let VirtualRoot::Package(spec) = path.root() {
            // a file of an installed package of the preview namespace, nothing else (TYP-010)
            let name = format!("{spec:?}");
            return self.store.as_ref().and_then(|s| s.read(spec.namespace.as_str(), spec.name.as_str(), &spec.version.to_string(), path.vpath().get_without_slash())).map(Bytes::new).ok_or_else(|| FileError::NotFound(name.into()));
        }
        let name = Shale::name(id).ok_or_else(|| FileError::NotFound(format!("{id:?}").into()))?;
        self.files.get(&name).map(|b| Bytes::new(b.clone())).ok_or_else(|| FileError::NotFound(name.into()))
    }

    fn font(&self, index: usize) -> Option<Font> {
        if Instant::now() >= self.deadline {
            return None;
        }
        self.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        Datetime::from_ymd(self.today.0, self.today.1, self.today.2)
    }
}

/// Compile `source` (the file `main.typ`) with `files` next to it to a PDF. The errors are the messages of the compiler. `fonts` are the
/// font files an export chose (`fonts::choose`), which come before the bundled ones; `store` holds the packages of Typst Universe
/// that a template of the catalogue imports (none: a package is a file that is not found). The compile stops being waited for after
/// [`COMPILE_LIMIT`] or when `cancel` is set (SEC-082).
pub fn pdf(source: String, files: HashMap<String, Vec<u8>>, fonts: &[Vec<u8>], store: Option<&Store>, cancel: Option<&Cancel>) -> Result<Compiled, Vec<String>> {
    pdf_within(source, files, fonts, store, cancel, COMPILE_LIMIT)
}

/// [`pdf`] with the time `limit` it may take. Typst cannot be interrupted, so the compile runs on a thread of its own and the caller waits
/// for it with a deadline: past it, or on a cancel, the export fails and the thread is left to end by itself (the world refuses it every
/// file and font after the deadline, which ends a document that keeps loading; one that only computes runs on until it is done).
pub(super) fn pdf_within(source: String, files: HashMap<String, Vec<u8>>, fonts: &[Vec<u8>], store: Option<&Store>, cancel: Option<&Cancel>, limit: Wall) -> Result<Compiled, Vec<String>> {
    let deadline = Instant::now() + limit;
    let (fonts, store) = (fonts.to_vec(), store.cloned());
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("typst-compile".into())
        .spawn(move || {
            let _ = tx.send(compile(source, files, &fonts, store.as_ref(), deadline));
        })
        .map_err(|e| vec![format!("The compile could not be started ({e})")])?;
    loop {
        if cancel.is_some_and(Cancel::is_cancelled) {
            return Err(vec![crate::pdf::export::CANCELLED.to_string()]);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(vec![format!("The compile took longer than {} seconds and was stopped", limit.as_secs().max(1))]);
        }
        match rx.recv_timeout(left.min(POLL)) {
            Ok(done) => return done,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(vec!["The compile ended without a result".to_string()]),
        }
    }
}

/// The compile itself, on the thread of [`pdf_within`].
fn compile(source: String, files: HashMap<String, Vec<u8>>, fonts: &[Vec<u8>], store: Option<&Store>, deadline: Instant) -> Result<Compiled, Vec<String>> {
    let world = Shale::new("main.typ", source, files, fonts, store, deadline).ok_or_else(|| vec!["no main file".to_string()])?;
    let done = typst::compile::<PagedDocument>(&world);
    let warnings: Vec<String> = done.warnings.iter().filter(|w| w.severity == Severity::Warning).map(|w| w.message.to_string()).collect();
    let doc = done.output.map_err(|errs| errs.iter().map(|e| e.message.to_string()).collect::<Vec<_>>())?;
    let bytes = typst_pdf::pdf(&doc, &PdfOptions::default()).map_err(|errs| errs.iter().map(|e| e.message.to_string()).collect::<Vec<_>>())?;
    Ok(Compiled { pdf: bytes, pages: doc.pages().len(), warnings })
}
