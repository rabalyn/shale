//! Compile Typst source to a PDF inside the process (TYP-003, ADR-0053, #705): the `typst` library
//! with a [`World`] that holds its files in memory (the document, the template, the `.bib`, the
//! pictures) and the fonts of `fonts` (those the export chose and the few Shale bundles). No file of the machine is read and no process is started. Packages of Typst Universe are not fetched: a
//! file in a `@preview/…` package is "not found" (the report says how a real engine would get them).

use super::packages::Store;
use std::collections::HashMap;
use typst::diag::{FileError, FileResult, Severity};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;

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
}

fn project(path: &str) -> Option<FileId> {
    Some(RootedPath::new(VirtualRoot::Project, VirtualPath::new(path).ok()?).intern())
}

impl Shale {
    fn new(main: &str, source: String, mut files: HashMap<String, Vec<u8>>, chosen: &[Vec<u8>], store: Option<&Store>) -> Option<Shale> {
        // the fonts the export chose first (TYP-008), then the few Shale bundles
        let fonts: Vec<Font> = chosen.iter().flat_map(|data| Font::iter(Bytes::new(data.clone()))).chain(super::fonts::bundled().into_iter().flat_map(|data| Font::iter(Bytes::new(data)))).collect();
        files.insert(main.to_string(), source.into_bytes());
        let (y, m, d) = crate::calendar::time::civil_from_days(crate::calendar::time::today());
        Some(Shale { library: LazyHash::new(Library::default()), book: LazyHash::new(FontBook::from_fonts(&fonts)), fonts, main: project(main)?, files, today: (y, m as u8, d as u8), store: store.cloned() })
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
        self.fonts.get(index).cloned()
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        Datetime::from_ymd(self.today.0, self.today.1, self.today.2)
    }
}

/// Compile `source` (the file `main.typ`) with `files` next to it to a PDF. The errors are the messages of the compiler. `fonts` are the
/// font files an export chose (`fonts::choose`), which come before the bundled ones; `store` holds the packages of Typst Universe
/// that a template of the catalogue imports (none: a package is a file that is not found).
pub fn pdf(source: String, files: HashMap<String, Vec<u8>>, fonts: &[Vec<u8>], store: Option<&Store>) -> Result<Compiled, Vec<String>> {
    let world = Shale::new("main.typ", source, files, fonts, store).ok_or_else(|| vec!["no main file".to_string()])?;
    let done = typst::compile::<PagedDocument>(&world);
    let warnings: Vec<String> = done.warnings.iter().filter(|w| w.severity == Severity::Warning).map(|w| w.message.to_string()).collect();
    let doc = done.output.map_err(|errs| errs.iter().map(|e| e.message.to_string()).collect::<Vec<_>>())?;
    let bytes = typst_pdf::pdf(&doc, &PdfOptions::default()).map_err(|errs| errs.iter().map(|e| e.message.to_string()).collect::<Vec<_>>())?;
    Ok(Compiled { pdf: bytes, pages: doc.pages().len(), warnings })
}
