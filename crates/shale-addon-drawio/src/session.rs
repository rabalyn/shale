//! One open diagram (DIO-090, DIO-091): the parsed file, the output folder of the session and what has been written there. A page is rendered
//! once: its display list and its pictures are written as **new** files and the answer is kept, so asking for the page again costs neither work nor
//! budget. A picture has a name that is unique over all pages of the session (`picture-<n>.<ext>`; the display list of the scene names them
//! per page), and a picture of the same bytes that was written for an earlier page is reused. The pictures of a session add up to at most 64 MiB
//! (EXT-360): the budget the scene gets for a page is what is left of it.
//!
//! **What is held** (DIO-097): the model of the file for as long as the session is open, which for a file of 32 MiB that unpacks to 128 MiB is of
//! that order, and a few numbers for each picture written; the bytes of the file, the display lists and the pictures are not kept.

use crate::answer::fit_notes;
use crate::edit::Editor;
use crate::links::clean_name;
use crate::output;
use crate::scene::picture::PICTURE_BUDGET;
use crate::scene::{display_page_with, Options, PictureBlob, Rendered};
use crate::{Diagram, Limits};
use shale_source_protocol::{DiagramEdit, DiagramEdited, DiagramOpened, DiagramPageFile, DiagramPageInfo, DiagramSave, DiagramSaved, PictureMedia, MAX_DISPLAY_LIST_BYTES};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

/// What a cancelled call says.
pub const CANCELLED: &str = "The call was cancelled.";

/// The reason a file is read-only when the host did not ask to edit it.
pub const READ_ONLY: &str = "The draw.io add-on shows this file without changing it.";

/// A picture written to the output folder.
struct Written {
    media: PictureMedia,
    name: String,
    len: usize,
}

/// An open diagram.
pub struct Session {
    diagram: Diagram,
    out_dir: PathBuf,
    /// The answer for each page that was rendered, by its position in the file.
    answered: HashMap<usize, DiagramPageFile>,
    /// The pictures written, by the hash of their media type and bytes; equal hashes are told apart by reading the file back.
    pictures: HashMap<u64, Vec<Written>>,
    /// The file as text when the host asked to edit it, else why it is read-only.
    editor: Result<Editor, String>,
    /// Counts the edits; names the state of the diagram.
    revision: u64,
    /// The files written by `diagram/save`.
    saves: usize,
    /// How many pictures were written: the number in the next name.
    count: usize,
    /// The bytes of the pictures written.
    used: usize,
    /// The bytes all pictures of the file may have together: [`PICTURE_BUDGET`], a small number in a test.
    budget: usize,
}

/// The hash of a picture: its media type and its bytes.
fn digest(blob: &PictureBlob) -> u64 {
    let mut hasher = DefaultHasher::new();
    blob.media.as_str().hash(&mut hasher);
    blob.bytes.hash(&mut hasher);
    hasher.finish()
}

/// The extension of a picture name the scene made (`picture-3.png`): letters and digits, else `bin`.
fn extension_of(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() && ext.len() <= 8 && ext.bytes().all(|b| b.is_ascii_alphanumeric()) => ext,
        _ => "bin",
    }
}

impl Session {
    pub fn new(diagram: Diagram, out_dir: PathBuf) -> Session {
        Session::with_budget(diagram, out_dir, PICTURE_BUDGET)
    }

    /// A session whose pictures may add up to `budget` bytes.
    pub fn with_budget(diagram: Diagram, out_dir: PathBuf, budget: usize) -> Session {
        Session { diagram, out_dir, answered: HashMap::new(), pictures: HashMap::new(), editor: Err(READ_ONLY.to_string()), revision: 0, saves: 0, count: 0, used: 0, budget }
    }

    /// The answer of `diagram/open`: the pages, the notes of the reader, the reason for the read-only state if there is one, and the revision.
    pub fn opened(&self) -> DiagramOpened {
        let pages = self.diagram.pages.iter().map(|p| DiagramPageInfo { id: p.item_id.clone(), name: clean_name(&p.name) }).collect();
        DiagramOpened { pages, read_only: self.editor.as_ref().err().cloned(), notes: fit_notes(self.diagram.notes()), revision: self.revision }
    }

    /// Makes the file editable: `bytes` are the ones the diagram was read from.
    pub fn edit_from(&mut self, bytes: &[u8]) {
        self.editor = Editor::new(bytes, &self.diagram, &Limits::STANDARD);
    }

    fn index_of(&self, id: &str) -> Result<usize, String> {
        self.diagram.pages.iter().position(|p| p.item_id == id).ok_or_else(|| "The diagram has no such page.".to_string())
    }

    fn check_revision(&self, revision: u64) -> Result<(), String> {
        (revision == self.revision).then_some(()).ok_or_else(|| "The diagram has changed in the meantime; the change was not made.".to_string())
    }

    /// `diagram/edit`: all ops or none. Afterwards the pages are drawn anew.
    pub fn edit(&mut self, req: &DiagramEdit, cancelled: &dyn Fn() -> bool) -> Result<DiagramEdited, String> {
        self.check_revision(req.revision)?;
        let index = self.index_of(&req.page)?;
        let editor = self.editor.as_mut().map_err(|why| why.clone())?;
        let done = editor.apply(&mut self.diagram, index, &req.ops, &Limits::STANDARD, cancelled)?;
        self.revision += 1;
        self.answered.remove(&index);
        Ok(DiagramEdited { revision: self.revision, removed: done.removed, inverse: done.inverse })
    }

    /// `diagram/save`: the file the diagram now is, as a new file of the output folder. No file of the user is touched.
    pub fn save(&mut self, req: &DiagramSave) -> Result<DiagramSaved, String> {
        self.check_revision(req.revision)?;
        let editor = self.editor.as_ref().map_err(|why| why.clone())?;
        let bytes = editor.save(req.now.as_deref(), &Limits::STANDARD)?;
        self.saves += 1;
        let file = format!("saved-{}.drawio", self.saves);
        output::write_new(&self.out_dir, &file, &bytes)?;
        Ok(DiagramSaved { revision: self.revision, file, bytes: bytes.len() as u64 })
    }

    /// Whether the file has a page with this id.
    pub fn has_page(&self, id: &str) -> bool {
        self.diagram.pages.iter().any(|p| p.item_id == id)
    }

    /// The display list of the page `id`, written as a new file of the output folder with the pictures it names: the answer for `diagram/page`.
    /// The page was rendered before: the same answer with the same notes, nothing written. The notes are those of the scene (what is shown as a box, pictures not shown), at most 16. `cancelled` is asked between the steps.
    pub fn page(&mut self, id: &str, cancelled: &dyn Fn() -> bool) -> Result<DiagramPageFile, String> {
        let index = self.index_of(id)?;
        if let Some(done) = self.answered.get(&index) {
            return Ok(done.clone());
        }
        // (the scene's budget is of one page; what the session has written already is counted when the pictures are stored, where one written before costs nothing)
        let options = Options { picture_budget: self.budget, ..Options::default() };
        let Rendered { mut page, pictures, mut notes } = display_page_with(&self.diagram, index, &Limits::STANDARD, &options).map_err(|e| e.to_string())?;
        let names = self.store_pictures(pictures, cancelled)?;
        let mut over = 0usize;
        for item in &mut page.items {
            let Some(picture) = &mut item.picture else { continue };
            match names.get(&picture.file).ok_or_else(|| "A picture of the page is missing.".to_string())? {
                Some(name) => picture.file.clone_from(name),
                None => {
                    item.picture = None;
                    over += 1;
                }
            }
        }
        if over > 0 {
            notes.push(format!("{over} {} not shown: the pictures of the file add up to more than can be shown.", if over == 1 { "picture is" } else { "pictures are" }));
        }
        let bytes = serde_json::to_vec(&page).map_err(|_| "The page could not be written.".to_string())?;
        if bytes.len() as u64 > MAX_DISPLAY_LIST_BYTES {
            return Err(format!("This page is too large to show: its display list is more than {} MiB.", MAX_DISPLAY_LIST_BYTES >> 20));
        }
        if cancelled() {
            return Err(CANCELLED.to_string());
        }
        // (a page drawn after an edit is a new file: an existing one is never replaced)
        let file = if self.revision == 0 { format!("page-{}.json", index + 1) } else { format!("page-{}-{}.json", index + 1, self.revision) };
        output::write_new(&self.out_dir, &file, &bytes)?;
        let answer = DiagramPageFile { file, bytes: bytes.len() as u64, notes: fit_notes(notes) };
        self.answered.insert(index, answer.clone());
        Ok(answer)
    }

    /// Writes the pictures of a page that are not in the folder yet; the names the scene gave, by the names of the session (none for one that is over the session's budget).
    fn store_pictures(&mut self, blobs: Vec<PictureBlob>, cancelled: &dyn Fn() -> bool) -> Result<HashMap<String, Option<String>>, String> {
        let mut names = HashMap::new();
        for blob in blobs {
            if cancelled() {
                return Err(CANCELLED.to_string());
            }
            let name = self.store_picture(&blob)?;
            names.insert(blob.name, name);
        }
        Ok(names)
    }

    /// The name of the file that holds this picture: one written before when it holds the same bytes, else a new one.
    fn store_picture(&mut self, blob: &PictureBlob) -> Result<Option<String>, String> {
        let key = digest(blob);
        let same = self.pictures.get(&key).and_then(|list| list.iter().find(|w| w.media == blob.media && w.len == blob.bytes.len() && output::has_content(&self.out_dir, &w.name, &blob.bytes)));
        if let Some(found) = same {
            return Ok(Some(found.name.clone()));
        }
        if blob.bytes.len() > self.budget.saturating_sub(self.used) {
            return Ok(None);
        }
        let name = format!("picture-{}.{}", self.count + 1, extension_of(&blob.name));
        output::write_new(&self.out_dir, &name, &blob.bytes)?;
        self.count += 1;
        self.used = self.used.saturating_add(blob.bytes.len());
        self.pictures.entry(key).or_default().push(Written { media: blob.media.clone(), name: name.clone(), len: blob.bytes.len() });
        Ok(Some(name))
    }
}
