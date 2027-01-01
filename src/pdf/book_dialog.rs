//! The folder part of the export dialog (BOOK-010, #306): the reading order of the book, to check
//! before exporting, and the export itself as a background job with progress and Cancel (JOB-001),
//! a task of the busy registry (JOB-013): while it runs, no second export starts and the corner
//! indicator lists it with its own Cancel.

use crate::busy::{self, Busy, Key};
use crate::clickable::CollapsingPointer;
use crate::pdf::board::{self, export_board};
use crate::pdf::book::{self, Order, Plan};
use crate::pdf::book_export::{export_book_made, Progress};
use crate::pdf::export::ExportOptions;
use crate::pdf::export_fonts::Made;
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, Modifiers, Sense, Ui};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// The export of a folder as one PDF, as a task (JOB-013).
pub const PDF_EXPORT: Key = Key::new("pdf-export");

/// What the reading order asked for in a frame (BOOK-037).
#[derive(Default)]
struct Acts {
    select: Option<usize>,
    /// a handle was dropped on a line: (from line, to line)
    dropped: Option<(usize, usize)>,
    /// Alt+Up (-1) or Alt+Down (1) on the selected line
    by: isize,
    save: bool,
    reset: bool,
}

/// The order of one folder to write into its folder note (BOOK-038).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderSave {
    /// the folder (`""` the vault's top)
    pub dir: PathBuf,
    /// its folder note; none: the folder has none and the save makes one
    pub note: Option<PathBuf>,
    /// the names of its notes and subfolders, in reading order
    pub names: Vec<String>,
}

/// A running export. Dropping it (the dialog closed, or Cancel) stops it between two notes.
pub struct Job {
    job: busy::Job<Result<Made, String>>,
    progress: Arc<Progress>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.job.cancel();
    }
}

/// The choices of the dialog of a folder that a note's dialog has not.
pub struct BookExport {
    /// The folder: `""` is the vault. For a board, the board note (BOARD-030).
    pub folder: PathBuf,
    /// `folder` is a board note: the book is the board and the notes of its cards
    pub board: bool,
    /// The reading order, or why there is no book.
    pub plan: Result<Plan, String>,
    /// the reading order with the books of their own printed as parts (BOOK-026), for the box that includes them
    included: Result<Plan, String>,
    /// the `.bib` file the book uses when it names none, and which: the only one of its folder (BOOK-027)
    picked_bib: Option<PathBuf>,
    /// the two plans as the folders say them, for Reset and for what the saved order differs from (BOOK-037)
    base: (Result<Plan, String>, Result<Plan, String>),
    /// the reading order as moved in the dialog and not saved (BOOK-037); the export follows it
    pub order: Order,
    /// the line (folder, name) that the keys Alt+Up and Alt+Down move
    selected: Option<(PathBuf, String)>,
    /// "Save as the folder's order" was pressed: the window writes it (BOOK-038)
    pub save_order_asked: bool,
    pub job: Option<Job>,
    /// what the export that has just ended said about fonts (PDF-037)
    warnings: Vec<String>,
    busy: Busy,
    /// tests: the job waits until this is set (or it is cancelled), so it is listed as running
    /// for as long as the test wants
    #[cfg(test)]
    gate: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl BookExport {
    pub fn new(vault: &Vault, folder: &Path, busy: &Busy) -> Self {
        let (plan, included) = (book::plan(vault, folder), book::plan_with(vault, folder, true));
        BookExport {
            folder: folder.to_path_buf(),
            board: false,
            base: (plan.clone(), included.clone()),
            plan,
            included,
            order: Order::default(),
            selected: None,
            save_order_asked: false,
            picked_bib: crate::pdf::book::picked_bibliography(vault, folder),
            job: None,
            warnings: Vec::new(),
            busy: busy.clone(),
            #[cfg(test)]
            gate: None,
        }
    }

    /// The export of the board note `rel`: the board and the notes of its cards (BOARD-030).
    pub fn for_board(vault: &Vault, rel: &Path, busy: &Busy) -> Self {
        BookExport {
            folder: rel.to_path_buf(),
            board: true,
            plan: board::plan_of(vault, rel),
            included: board::plan_of(vault, rel),
            base: (board::plan_of(vault, rel), board::plan_of(vault, rel)),
            order: Order::default(),
            selected: None,
            save_order_asked: false,
            picked_bib: None,
            job: None,
            warnings: Vec::new(),
            busy: busy.clone(),
            #[cfg(test)]
            gate: None,
        }
    }

    /// Whether the folder has a book of its own in it (BOOK-026): the dialog then has the box that prints it as a part.
    pub fn has_nested_books(&self) -> bool {
        self.plan.as_ref().is_ok_and(|p| p.lines().iter().any(|l| l.book))
    }

    /// The plan the dialog shows: with the books of their own as parts or without (BOOK-026).
    fn shown(&self, include_books: bool) -> &Result<Plan, String> {
        if include_books {
            &self.included
        } else {
            &self.plan
        }
    }

    /// Whether the reading order differs from what the folders say (BOOK-037).
    pub fn order_changed(&self) -> bool {
        self.plan != self.base.0 || self.included != self.base.1
    }

    /// Put the entries of the folder `parent` in the order `names`, in both plans (BOOK-037).
    fn apply(&mut self, parent: &Path, names: Vec<String>) {
        for plan in [&mut self.plan, &mut self.included].into_iter().filter_map(|p| p.as_mut().ok()) {
            plan.reorder(parent, &names);
        }
        self.order.0.insert(parent.to_path_buf(), names);
    }

    /// Move the entry `name` of the folder `parent` to the place of the entry `to` of the same folder (BOOK-037).
    pub fn move_to(&mut self, include_books: bool, parent: &Path, name: &str, to: &str) {
        let Ok(plan) = self.shown(include_books) else { return };
        let mut names = plan.siblings(parent);
        let (Some(i), Some(j)) = (names.iter().position(|n| n == name), names.iter().position(|n| n == to)) else { return };
        let moved = names.remove(i);
        names.insert(j, moved);
        self.apply(parent, names);
    }

    /// Move the entry `name` of the folder `parent` one place up (-1) or down (1) (BOOK-037).
    pub fn move_by(&mut self, include_books: bool, parent: &Path, name: &str, delta: isize) {
        let Ok(plan) = self.shown(include_books) else { return };
        let names = plan.siblings(parent);
        let Some(i) = names.iter().position(|n| n == name) else { return };
        if let Some(to) = i.checked_add_signed(delta).and_then(|j| names.get(j)) {
            let to = to.clone();
            self.move_to(include_books, parent, name, &to);
        }
    }

    /// Back to the order the folders say (BOOK-037).
    pub fn reset_order(&mut self) {
        self.plan = self.base.0.clone();
        self.included = self.base.1.clone();
        self.order = Order::default();
    }

    /// What saving the order writes (BOOK-038): for every folder whose order differs from the saved one, its
    /// folder note, or none when it has no folder note yet, and the names in the new order.
    pub fn order_saves(&self, include_books: bool) -> Vec<OrderSave> {
        let (Ok(plan), Ok(base)) = (self.shown(include_books), if include_books { &self.base.1 } else { &self.base.0 }) else { return Vec::new() };
        self.order.0.keys().filter(|dir| plan.siblings(dir) != base.siblings(dir)).map(|dir| OrderSave { dir: dir.clone(), note: plan.note_of(dir), names: plan.siblings(dir) }).collect()
    }

    pub fn working(&self) -> bool {
        self.job.is_some()
    }

    /// Whether Export can be pressed: there is a book and no export of a book runs (in this dialog
    /// or in one that was closed while its export was still stopping).
    pub fn can_export(&self) -> bool {
        self.plan.is_ok() && self.job.is_none() && !self.busy.is_running(&PDF_EXPORT)
    }

    /// Lay the book out as a job: the vault at `root` is read again there, so the window stays free.
    /// False: an export of a book already runs, and nothing starts.
    pub fn start(&mut self, root: PathBuf, mut opts: ExportOptions, notify: impl FnOnce() + Send + 'static) -> bool {
        let label = match &self.plan {
            Ok(plan) => format!("Exporting “{}” to PDF…", plan.title),
            Err(_) => "Exporting to PDF…".to_string(),
        };
        let Some(mut task) = self.busy.begin(PDF_EXPORT, label) else { return false };
        // the export follows the order of the dialog, saved or not (BOOK-037)
        opts.order = self.order.clone();
        let progress = Arc::new(Progress::with_cancel(task.cancellable()));
        let (p, folder, board) = (progress.clone(), self.folder.clone(), self.board);
        #[cfg(test)]
        let gate = self.gate.clone();
        let job = task.run(
            move || {
                #[cfg(test)]
                while gate.as_ref().is_some_and(|g| !g.load(Ordering::SeqCst)) && !p.cancel.is_cancelled() {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                // every note and picture of the book from one state of the vault (DATA-040)
                crate::one_state::read(&root, crate::one_state::Side::Window, &|| p.cancel.is_cancelled(), &|| {}, || {
                    // each try compiles with a ticket of its own (DATA-040, #1593)
                    if let Some(engine) = &opts.engine {
                        engine.ready()?;
                    }
                    let vault = Vault::open_existing(&root).map_err(|e| format!("Could not read the vault: {e}"))?;
                    if board {
                        export_board(&vault, &folder, &opts, Some(&p))
                    } else {
                        export_book_made(&vault, &folder, &opts, Some(&p))
                    }
                })
            },
            notify,
        );
        self.job = Some(Job { job, progress });
        true
    }

    /// Stop the export that is running.
    pub fn cancel(&mut self) {
        self.job = None;
    }

    /// What the finished job made, once: the PDF or why not.
    pub fn poll(&mut self) -> Option<Result<Vec<u8>, String>> {
        let got = self.job.as_ref()?.job.try_recv().ok()?;
        self.job = None;
        Some(got.and_then(|r| r).map(|made| {
            self.warnings = made.warnings;
            made.bytes
        }))
    }

    /// What the export that has just ended has to say about fonts (PDF-037), once.
    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// The notes laid out so far and all of them, while a job runs.
    pub fn progress(&self) -> Option<(usize, usize)> {
        let p = &self.job.as_ref()?.progress;
        Some((p.done.load(Ordering::SeqCst), p.total.load(Ordering::SeqCst)))
    }

    /// Do what the lines asked for: select, move, reset, ask the window to save.
    fn act(&mut self, lines: &[book::Line], include_books: bool, acts: Acts) {
        if let Some(l) = acts.select.and_then(|n| lines.get(n)) {
            self.selected = Some((l.parent.clone(), l.name.clone()));
        }
        if let Some((from, to)) = acts.dropped {
            if let (Some(a), Some(b)) = (lines.get(from), lines.get(to)) {
                if a.parent == b.parent {
                    self.move_to(include_books, &a.parent, &a.name, &b.name);
                }
            }
        }
        if let Some((parent, name)) = self.selected.clone().filter(|_| acts.by != 0) {
            self.move_by(include_books, &parent, &name, acts.by);
        }
        if acts.reset {
            self.reset_order();
        }
        self.save_order_asked |= acts.save;
    }

    /// The collapsible *Reading order* and the state of the export. The lines can be moved among their siblings,
    /// by dragging the handle or with Alt+Up and Alt+Down on the selected line (BOOK-037).
    pub fn show(&mut self, ui: &mut Ui, include_books: bool, rec: &mut dyn FnMut(&str, egui::Response) -> egui::Response) {
        let muted = |t: &str| egui::RichText::new(t).color(theme::palette().muted);
        if let Some(file) = &self.picked_bib {
            rec("picked-bib", ui.label(muted(&format!("Bibliography: {} (the only .bib file of the folder)", file.display()))));
        }
        let lines = self.shown(include_books).as_ref().map(Plan::lines).map_err(|e| e.clone());
        match lines {
            Err(e) => {
                rec("no-book", crate::theme::problem(ui, &e));
            }
            Ok(lines) => {
                let mut acts = Acts::default();
                let movable = !self.board;
                let selected = self.selected.clone();
                let head = egui::CollapsingHeader::new("Reading order").id_salt("book-order").default_open(false).show_pointer(ui, |ui| {
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        for (n, l) in lines.iter().enumerate() {
                            let text = match &l.number {
                                Some(num) => format!("{num}  {}", l.title),
                                None if l.book => format!("{}  (a book of its own, left out)", l.title),
                                None => format!("{}  (left out: export: false)", l.title),
                            };
                            let mut rich = egui::RichText::new(text);
                            rich = if l.left_out {
                                rich.color(theme::palette().muted)
                            } else if l.part {
                                rich.strong()
                            } else {
                                rich
                            };
                            let row = ui.horizontal(|ui| {
                                ui.add_space(l.depth as f32 * 14.0);
                                if movable {
                                    let grip = ui.dnd_drag_source(ui.make_persistent_id(("order-grip", n)), n, |ui| ui.label("⠿")).response;
                                    rec(&format!("order:{n}:grip"), grip.on_hover_text("Drag to move among the entries of the folder"));
                                }
                                let mine = selected.as_ref().is_some_and(|(p, name)| *p == l.parent && *name == l.name);
                                let label = rec(&format!("order:{n}"), crate::clickable::pointer(ui.selectable_label(mine && movable, rich)));
                                if movable && label.clicked() {
                                    acts.select = Some(n);
                                }
                            });
                            // a handle dragged here lands on this line
                            let zone = ui.interact(row.response.rect, ui.make_persistent_id(("order-drop", n)), Sense::hover());
                            if movable && zone.dnd_hover_payload::<usize>().is_some() {
                                ui.painter().hline(row.response.rect.x_range(), row.response.rect.bottom(), egui::Stroke::new(2.0, theme::palette().accent));
                            }
                            if let Some(from) = zone.dnd_release_payload::<usize>().filter(|_| movable) {
                                acts.dropped = Some((*from, n));
                            }
                        }
                    });
                    if movable && selected.is_some() {
                        let (up, down) = ui.input_mut(|i| (i.consume_key(Modifiers::ALT, egui::Key::ArrowUp), i.consume_key(Modifiers::ALT, egui::Key::ArrowDown)));
                        acts.by = if up {
                            -1
                        } else if down {
                            1
                        } else {
                            0
                        };
                    }
                    if movable && self.order_changed() {
                        let creates = self.order_saves(include_books).iter().any(|s| s.note.is_none());
                        ui.horizontal(|ui| {
                            let label = if creates { "Create the folder note with this order" } else { "Save as the folder's order" };
                            acts.save = rec("order-save", crate::clickable::pointer(ui.button(label))).on_hover_text("Writes the order into the property order of the folder's note").clicked();
                            acts.reset = rec("order-reset", crate::clickable::pointer(ui.button("Reset"))).on_hover_text("Back to the order the folders say").clicked();
                        });
                    }
                });
                rec("order", head.header_response);
                self.act(&lines, include_books, acts);
            }
        }
        if let Some((done, total)) = self.progress() {
            ui.horizontal(|ui| {
                ui.add(crate::spinner::Spinner::new().size(14.0));
                rec("working", ui.label(muted(&format!("Laying out the book: {done} of {total} notes. Cancel stops it."))));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Make the next jobs of `book` wait: the returned flag lets them go on.
    fn hold(book: &mut BookExport) -> Arc<std::sync::atomic::AtomicBool> {
        let gate = Arc::new(std::sync::atomic::AtomicBool::new(false));
        book.gate = Some(gate.clone());
        gate
    }

    fn wait_until_idle(busy: &Busy) {
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while busy.is_running(&PDF_EXPORT) {
            assert!(std::time::Instant::now() < end, "the job ends");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    // spec: BOOK-010, JOB-013
    #[test]
    fn cancel_stops_the_job_and_dropping_the_dialog_does_too() {
        let dir = test_dir::TestDir::new("book-cancel");
        std::fs::create_dir_all(dir.join("B")).unwrap();
        std::fs::write(dir.join("B/a.md"), "x\n").unwrap();
        let vault = Vault::open(&dir).unwrap();
        let busy = Busy::default();
        let mut book = BookExport::new(&vault, Path::new("B"), &busy);
        assert!(book.can_export() && !book.working() && book.progress().is_none());
        let gate = hold(&mut book);
        assert!(book.start(dir.to_path_buf(), ExportOptions::for_note(), || {}));
        assert!(book.working() && !book.can_export(), "no second export beside the running one");
        let listed = busy.info(&PDF_EXPORT);
        assert!(listed.as_ref().is_some_and(|t| t.cancellable && t.label.starts_with("Exporting “") && t.label.ends_with("” to PDF…")), "{listed:?}");
        let other = BookExport::new(&vault, Path::new("B"), &busy);
        assert!(!other.can_export(), "another dialog waits too (JOB-005)");
        assert!(other.busy.begin(PDF_EXPORT, "x").is_none());
        drop(other);
        let progress = book.job.as_ref().unwrap().progress.clone();
        book.cancel();
        assert!(!book.working() && book.poll().is_none() && progress.cancel.is_cancelled(), "Cancel tells the job to stop");
        wait_until_idle(&busy);
        assert!(book.start(dir.to_path_buf(), ExportOptions::for_note(), || {}));
        let progress = book.job.as_ref().unwrap().progress.clone();
        drop(book);
        assert!(progress.cancel.is_cancelled(), "a closed dialog stops it too");
        wait_until_idle(&busy);
        // a book that was done is handed over once
        let mut book = BookExport::new(&vault, Path::new("B"), &busy);
        gate.store(true, Ordering::SeqCst);
        book.gate = Some(gate);
        assert!(book.start(dir.to_path_buf(), ExportOptions::for_note(), || {}));
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        let made = loop {
            if let Some(m) = book.poll() {
                break m;
            }
            assert!(std::time::Instant::now() < end, "the job ends");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(made.unwrap().starts_with(b"%PDF") && book.poll().is_none() && !book.working());
    }
}
