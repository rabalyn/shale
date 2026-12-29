//! The state of one open diagram tab (EXT-378 to EXT-387): which stage it is in (looking at the file, opening, open, error, no add-on), the session of the helper, the pages that were
//! read (a few, bounded), the camera and the choices of the person (the layers shown), and what the tab says besides. **It writes nothing** (the edits are in `edit`): the file of the vault is only read (by the
//! worker of the add-on, and its fingerprint by a job), never written, moved or removed. A [`DiagramTab::tick`] each frame takes in what the replies and jobs brought; it never waits.
//! The pages, the reload and the painting are in the files next to this one.

use super::pictures::Pictures;
use crate::diagram::PageIndex;
use crate::diagram_canvas::Camera;
use crate::extension::diagram::{DiagramError, Diagrams, Format, Formats, Match, Opened, Opening, PageRead, Reply, Session, Source, Unavailable};
use crate::vault::{FileStamp, Stamp};
use eframe::egui::{Context, Rect};
use shale_source_protocol::DisplayPage;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::SystemTime;

/// How many pages are kept after they were read (the one shown and the last few others).
pub(super) const MAX_CACHED_PAGES: usize = 4;

/// How many items the kept pages hold in all; the oldest page goes first when it is more (a page is never dropped while it is shown).
pub(super) const MAX_CACHED_ITEMS: usize = 60_000;

/// What the tab shows.
pub(super) enum Stage {
    /// The fingerprint of the file is taken first (off the window's thread), so that a change made while the diagram opens is not missed.
    Stamping(Receiver<Result<Option<FileStamp>, String>>),
    /// `diagram/open` is on its way.
    Opening(Reply<Opened>),
    /// What the data folder and the recovery folder hold for the diagram is read on a job before it is shown.
    Reading(Receiver<Result<Looked, String>>),
    Open,
    /// The sentence the person reads, and "Try again".
    Error(String),
    /// An add-on claims the file and cannot open it now (EXT-365).
    Unavailable(Unavailable),
    /// No installed add-on opens this kind of file (it was removed, or none claims it).
    NoAddon,
}

/// The format the tab opened its file with, kept so that a change of the add-on (switched off, updated, removed) is seen.
pub(super) struct Meta {
    pub format: Format,
    pub suffix: String,
    pub read_only_suffix: bool,
}

impl DiagramTab {
    /// The suffix of the format the diagram was opened with.
    pub(in crate::app) fn ending(&self) -> Option<String> {
        self.meta.as_ref().map(|m| m.suffix.clone())
    }
}

/// One page that was read.
pub(super) struct Shown {
    pub page: DisplayPage,
    /// What the add-on could not draw on this page (inert, bounded): the notes menu shows them apart from the file's, and they change with the page shown (EXT-345).
    pub notes: Vec<String>,
    /// Made once when the page arrives, never per frame (EXT-368).
    pub index: PageIndex,
    pub pictures: Pictures,
    /// The page was asked for again once because a picture was gone (EXT-380).
    pub regot: bool,
    /// What it shows may be old (the file was opened again, its request was cancelled, its pictures were let go): showing it asks for it again (EXT-381).
    pub stale: bool,
}

/// Why a page is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// The person chose it.
    Switch,
    /// The file was opened again.
    Reload,
    /// A picture was gone (once).
    Gone,
}

/// A page that is on its way.
pub(super) struct Want {
    pub id: String,
    pub reply: Reply<PageRead>,
    pub why: Why,
}

/// The answer of `diagram/open` with what [`DiagramTab::look_up`] read for it.
pub(in crate::app) struct Looked {
    pub opened: Opened,
    pub files: DocFiles,
}

/// What the folders of Shale hold for a diagram that may be edited: the fingerprint of what Shale wrote last, and edits that were not saved.
pub(in crate::app) struct DocFiles {
    ours: Option<Stamp>,
    found: Option<super::recover::Found>,
}

/// What the tab says besides the diagram.
#[derive(Default)]
pub(super) struct Notes {
    /// The file changed and could not be opened again; what is shown is the old one.
    pub reload_error: Option<String>,
    /// A page could not be read.
    pub page_error: Option<String>,
    /// The file is gone from the disk; what is shown was read before.
    pub file_gone: bool,
    /// A picture is gone and could not be got again (what was on screen stays).
    pub picture_gone: bool,
}

/// The watch on the file: what it looked like when the diagram was opened and what the vault's index said at the last look (EXT-364).
#[derive(Default)]
pub(in crate::app) struct Watch {
    pub(crate) opened: Option<FileStamp>,
    pub seen: Option<SystemTime>,
    pub check: Option<Receiver<Result<Option<FileStamp>, String>>>,
    /// The check was asked for by the person (Reload): the file is opened again whatever it looks like.
    pub force: bool,
    pub reopen: Option<(Reply<Opened>, Option<FileStamp>)>,
    /// The file was opened again and the folders of Shale are being read for it.
    pub reading: Option<Receiver<Result<Looked, String>>>,
}

/// What the tab asks the window to do (the window owns the opener, the settings and the toasts).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Out {
    /// A web or mail address, for the opener of a link in a note.
    Url(String),
    /// A note or file of the vault, for the link opener of a note.
    Note {
        target: String,
        heading: Option<String>,
    },
    Toast(String),
    /// "Open in <external_name>" and "Open with the system's program": the existing function with its checks.
    OpenInProgram,
    /// Switch the add-on on.
    Enable(String),
    /// Write the edits now.
    Save,
    /// "Save my version as a separate file".
    SaveSeparately,
    /// Go to the page of the add-on in Settings.
    AddonPage(String),
}

/// What the tab needs of the window each frame.
pub(super) struct Env<'a> {
    pub formats: &'a Formats,
    pub diagrams: &'a Diagrams,
    /// The app's data folder, where the fingerprints of what Shale wrote are kept.
    pub data: &'a Path,
    /// The recovery folder, where edits that could not be saved are.
    pub recovery: &'a Path,
    pub abs: &'a Path,
    /// What the vault's index says the file's modification time is now: a change of it is what makes the tab look at the file (no polling of its own).
    pub indexed: Option<SystemTime>,
    pub ctx: &'a Context,
}

pub(in crate::app) struct DiagramTab {
    pub(in crate::app) rel: PathBuf,
    pub(super) stage: Stage,
    pub(super) meta: Option<Meta>,
    pub(in crate::app) session: Option<Session>,
    pub(super) opened: Option<Opened>,
    /// The page shown, and the page asked for by the person while it is on its way.
    pub(super) current: Option<String>,
    pub(super) target: Option<String>,
    pub(super) want: Option<Want>,
    /// The pages that were read, the one used longest ago first.
    pub(super) cache: Vec<(String, Shown)>,
    pub(super) camera: Camera,
    /// The next frame fits the page into the canvas (the first one of a page).
    pub(super) fit_due: bool,
    /// The canvas of the last frame.
    pub(super) canvas: Rect,
    /// The person's choice of a layer, by page and layer: the layers start as the page says (`visible`) and this wins.
    pub(super) layer_choice: HashMap<(String, String), bool>,
    pub(in crate::app) watch: Watch,
    /// Edits found in the recovery folder for this diagram, while the person has not said what to do with them.
    pub(super) offer: Option<super::recover::Offer>,
    pub(super) notes: Notes,
    /// The page that was shown before the diagram was started again (an add-on that was updated).
    pub(super) resume: Option<String>,
    /// The name of a page a link asked for (`[[x.drawio#Page]]`, EXT-388): shown when the diagram is open.
    pub(super) want_page: Option<String>,
    /// The id of the page a result asked for (a line of the search, a backlink, EXT-363): taken before the name, and a page the diagram no longer has leaves the first page shown.
    pub(super) want_page_id: Option<String>,
    /// The edits, for a diagram that may be edited.
    pub(in crate::app) doc: Option<super::edit::Doc>,
}

impl DiagramTab {
    pub(super) fn new(rel: PathBuf, indexed: Option<SystemTime>) -> DiagramTab {
        DiagramTab {
            rel,
            stage: Stage::NoAddon,
            meta: None,
            session: None,
            opened: None,
            current: None,
            target: None,
            want: None,
            cache: Vec::new(),
            camera: Camera::default(),
            fit_due: true,
            canvas: Rect::NOTHING,
            layer_choice: HashMap::new(),
            watch: Watch { seen: indexed, ..Watch::default() },
            notes: Notes::default(),
            resume: None,
            want_page: None,
            want_page_id: None,
            doc: None,
            offer: None,
        }
    }

    /// Takes in what came since the last frame. True when the registry of the formats is out of date (a helper turned out not to speak the feature).
    pub(super) fn tick(&mut self, env: &Env) -> bool {
        self.check_format(env);
        let stale = self.poll_stage(env);
        self.apply_wanted_page();
        self.poll_page();
        self.poll_pictures(env.ctx);
        self.poll_watch(env);
        stale
    }

    /// The add-on of the file changed (switched off, updated, removed, or back): end or start the session.
    fn check_format(&mut self, env: &Env) {
        // (edits that are not written stay with their session, whatever became of the add-on)
        if self.holds_edits() {
            return;
        }
        let found = env.formats.format_for(&self.rel);
        let unusable = matches!(self.stage, Stage::Unavailable(_) | Stage::NoAddon);
        match found {
            None => {
                let why = env.formats.unavailable_for(&self.rel);
                let same = match (&self.stage, &why) {
                    (Stage::Unavailable(now), Some(why)) => now == why,
                    (Stage::NoAddon, None) => true,
                    _ => false,
                };
                if !same {
                    self.end(why);
                }
            }
            Some(m) if unusable || self.meta.as_ref().is_none_or(|k| k.format.addon != m.format.addon || k.format.decl.id != m.format.decl.id || k.format.version != m.format.version) => self.start(env, m),
            Some(_) => {}
        }
    }

    /// Ends the session; the tab says why no add-on opens the file.
    fn end(&mut self, why: Option<Unavailable>) {
        self.resume = self.current.clone().or(self.resume.take());
        self.forget();
        self.stage = why.map_or(Stage::NoAddon, Stage::Unavailable);
    }

    /// Drops the session (which closes it) and everything read from it.
    fn forget(&mut self) {
        if let Some(session) = self.session.take() {
            session.close();
        }
        self.opened = None;
        self.doc = None;
        self.current = None;
        self.target = None;
        self.want = None;
        self.cache.clear();
        self.notes = Notes::default();
        self.watch.check = None;
        self.watch.reopen = None;
        self.watch.reading = None;
    }

    /// Starts (again) with the format `found`: the fingerprint of the file first, then `diagram/open`.
    pub(super) fn start(&mut self, env: &Env, found: Match) {
        self.resume = self.current.clone().or(self.resume.take());
        self.forget();
        self.meta = Some(Meta { format: found.format.clone(), suffix: found.suffix.to_string(), read_only_suffix: found.read_only });
        self.fit_due = true;
        let (abs, ctx) = (env.abs.to_path_buf(), env.ctx.clone());
        self.stage = Stage::Stamping(crate::jobs::spawn(move || FileStamp::of(&abs), move || ctx.request_repaint()));
    }

    /// "Try again" after an error: the same file with the same format.
    pub(super) fn retry(&mut self, env: &Env) {
        if let Some(found) = env.formats.format_for(&self.rel) {
            self.start(env, found);
        }
    }

    /// The stages that wait for something. True when the registry of the formats is out of date.
    fn poll_stage(&mut self, env: &Env) -> bool {
        match &mut self.stage {
            Stage::Stamping(rx) => {
                let stamp = match rx.try_recv() {
                    Err(TryRecvError::Empty) => return false,
                    Ok(Ok(stamp)) => stamp,
                    // (a look that failed is a fingerprint that is none: the file is looked at again at its next change)
                    Ok(Err(_)) | Err(TryRecvError::Disconnected) => None,
                };
                self.watch.opened = stamp;
                self.open_session(env);
                false
            }
            Stage::Opening(reply) => match reply.poll() {
                None => false,
                Some(Ok(opened)) => {
                    self.opened_with(opened, env);
                    false
                }
                Some(Err(e)) => {
                    let stale = matches!(e, DiagramError::Feature(_));
                    self.stage = Stage::Error(e.to_string());
                    stale
                }
            },
            Stage::Reading(rx) => {
                match rx.try_recv() {
                    Err(TryRecvError::Empty) => {}
                    Ok(Ok(looked)) => self.finish_open(looked.opened, Some(looked.files)),
                    Ok(Err(why)) => self.stage = Stage::Error(why),
                    Err(TryRecvError::Disconnected) => self.stage = Stage::Error(crate::i18n::tr("diagram-cancelled")),
                }
                false
            }
            _ => false,
        }
    }

    fn open_session(&mut self, env: &Env) {
        let Some(meta) = &self.meta else { return };
        let found = Match { format: &meta.format, suffix: &meta.suffix, read_only: meta.read_only_suffix };
        let Opening { session, reply } = env.diagrams.open_for_editing(found, Source::Path(env.abs.to_path_buf()));
        self.session = Some(session);
        self.stage = Stage::Opening(reply);
    }

    /// `diagram/open` answered: for a diagram that may be edited the folders of Shale are read first.
    fn opened_with(&mut self, opened: Opened, env: &Env) {
        if self.editable(&opened) {
            self.stage = Stage::Reading(self.look_up(opened, env));
        } else {
            self.finish_open(opened, None);
        }
    }

    /// The first page (the one that was shown before when it is still there) is asked for.
    fn finish_open(&mut self, opened: Opened, files: Option<DocFiles>) {
        let wanted = self.resume.take().filter(|id| opened.pages.iter().any(|p| p.id == *id));
        let Some(first) = wanted.or_else(|| opened.pages.first().map(|p| p.id.clone())) else {
            self.stage = Stage::Error(crate::i18n::tr("diagram-no-pages"));
            return;
        };
        self.start_doc(&opened, files);
        self.opened = Some(opened);
        self.stage = Stage::Open;
        self.request_page(first, Why::Switch);
    }

    pub(super) fn editable(&self, opened: &Opened) -> bool {
        opened.read_only.is_none() && self.meta.as_ref().is_some_and(|m| !m.read_only_suffix)
    }

    /// Reads on a job what [`Self::start_doc`] needs from the data folder and the recovery folder: either can be on a disk that is slow.
    pub(super) fn look_up(&self, opened: Opened, env: &Env) -> Receiver<Result<Looked, String>> {
        let (data, recovery, rel, abs, ctx) = (env.data.to_path_buf(), env.recovery.to_path_buf(), self.rel.clone(), env.abs.to_path_buf(), env.ctx.clone());
        let read = move || {
            let files = DocFiles { ours: super::written::read(&data, &abs), found: super::recover::find(&recovery, &rel, &abs, &opened.base) };
            Looked { opened, files }
        };
        crate::jobs::spawn(read, move || ctx.request_repaint())
    }

    /// The edits start from the bytes that were opened; `files` is none for a diagram that is only looked at.
    pub(super) fn start_doc(&mut self, opened: &Opened, files: Option<DocFiles>) {
        self.offer = None;
        self.doc = None;
        let Some(files) = files else { return };
        let mut doc = super::edit::Doc::new(std::sync::Arc::clone(&opened.base), files.ours);
        match files.found {
            Some(super::recover::Found::Offer(offer)) => self.offer = Some(offer),
            Some(super::recover::Found::Kept(json)) => doc.notices.push(super::edit::Notice::Told(crate::i18n::tr_args("diagram-edits-kept", &[("path", &json.display().to_string())]))),
            None => {}
        }
        self.doc = Some(doc);
    }

    /// Why the diagram is read-only, when it is.
    pub(super) fn read_only(&self) -> Option<&str> {
        self.opened.as_ref().and_then(|o| o.read_only.as_deref())
    }

    /// The page shown.
    pub(super) fn shown(&self) -> Option<&Shown> {
        let id = self.current.as_ref()?;
        self.cache.iter().find(|(k, _)| k == id).map(|(_, s)| s)
    }

    pub(super) fn shown_mut(&mut self) -> Option<&mut Shown> {
        let id = self.current.as_ref()?;
        self.cache.iter_mut().find(|(k, _)| k == id).map(|(_, s)| s)
    }
}
