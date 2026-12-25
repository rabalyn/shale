//! The helper's side of the protocol (DIO-064, DIO-090 to DIO-094, EXT-343 to EXT-345, EXT-359, EXT-360): `serve` reads the host's requests (stdio for the
//! helper binary, an in-process pipe for the host's tests and for Windows, EXT-008) and answers `ssp/hello`, `ssp/ping`, `tasks/cancel` and the methods of the
//! feature `diagrams`: `diagram/open`, `diagram/page`, `diagram/index`, `diagram/close`, `diagram/edit` and `diagram/save`. `diagram/relink` is
//! answered as not supported (a later phase, #1354). **Nothing is ever written but the output folder of a session, and no file of the input folder is
//! changed** (DIO-094).
//!
//! The request loop is the SDK's (`shale_addon_sdk::threaded`, EXT-251): a request runs on a thread of its own, so a ping or a `tasks/cancel` that arrives meanwhile is
//! answered at once. The host asks one thing at a time, and a page of a session is rendered under the lock of that session, so two calls of one session never mix. A
//! cancel is looked at between the steps of a call (the render itself cannot be interrupted: the host ends the helper after its grace, EXT-137) and answers the call with
//! an error.
//!
//! **The bounds.** At most [`MAX_SESSIONS`] sessions are open (a plain error for the next); a session holds the model of its file (see [`session`](crate::session)); the file
//! read is at most [`Limits::STANDARD`]'s 32 MiB, checked before and while reading; an answer is measured and never over what one message may hold ([`answer`](crate::answer)).
//! Every request that makes no sense (an unknown session, a page that is not there, a path that is not absolute, a name with a separator, a method of a later phase) is an
//! error answer with a sentence, never a panic.

use crate::answer::{fit_index, sentence, within_message, MAX_ANSWER};
use crate::input::read_input;
use crate::links::index_within;
use crate::output;
use crate::session::{Session, CANCELLED};
use crate::{Diagram, Limits};
use serde_json::{json, Value};
use shale_addon_sdk::error::{internal, invalid, params, result};
use shale_addon_sdk::hello::{hello as build_hello, V1_1};
use shale_addon_sdk::threaded::{self, Call, Handled, Options, Service};
use shale_source_protocol::framing::{RpcError, METHOD_NOT_FOUND};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, DiagramClose, DiagramEdit, DiagramIndex, DiagramIndexed, DiagramOpen, DiagramPage, DiagramSave, Hello, IndexedFile};
use shale_source_protocol::{DIAGRAM_CLOSE, DIAGRAM_EDIT, DIAGRAM_INDEX, DIAGRAM_OPEN, DIAGRAM_PAGE, DIAGRAM_SAVE};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// The add-on's id: the name of its helper `shale-source-drawio`, the key of its data folder.
pub const ID: &str = "drawio";

/// The id of the file format the manifest declares (`[[file_formats]]`, EXT-340); the host names it in `diagram/open`.
pub const FORMAT: &str = "drawio";

/// The most diagrams open at once in one helper (DIO-093).
pub const MAX_SESSIONS: usize = 16;

/// The stack of the thread of a request.
const STACK: usize = 16 * 1024 * 1024;

/// The empty diagram of `diagram/open` with `new` (EXT-514): one page, uncompressed, with the root cell and one layer. It is the same bytes every time (no clock, no
/// random number), and draw.io reads it.
const BLANK: &[u8] = br#"<mxfile host="Shale">
  <diagram id="page-1" name="Page-1">
    <mxGraphModel dx="800" dy="600" grid="1" gridSize="10" guides="1" tooltips="1" connect="1" arrows="1" fold="1" page="1" pageScale="1" pageWidth="850" pageHeight="1100" math="0" shadow="0">
      <root>
        <mxCell id="0"/>
        <mxCell id="1" parent="0"/>
      </root>
    </mxGraphModel>
  </diagram>
</mxfile>
"#;

/// The methods of a later phase, which this helper does not have (DIO-090).
const LATER: [&str; 1] = ["diagram/relink"];

const NOT_YET: &str = "The draw.io add-on cannot relink diagrams yet.";
const NO_SESSION: &str = "This diagram is not open in the add-on.";
const TOO_MANY: &str = "Too many diagrams are open in the draw.io add-on at once (at most 16). Close one first.";

/// Our `ssp/hello`: protocol 1.0 and 1.1 and the feature `diagrams` (EXT-004, EXT-343).
pub fn hello() -> Hello {
    build_hello(ID, env!("CARGO_PKG_VERSION"), "", &V1_1, &[feature::DIAGRAMS])
}

/// The key a `tasks/cancel` for a diagram call names (the host's: `<add-on id>/diagram`).
pub fn cancel_key() -> String {
    format!("{ID}/diagram")
}

/// A lock that a panic of another thread does not make unusable: the data is plain maps that stay consistent.
fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// An absolute path the host named, or an error.
fn absolute(field: &str, dir: &str) -> Result<PathBuf, RpcError> {
    let path = PathBuf::from(dir);
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(invalid(format!("{field} is not an absolute path")))
    }
}

/// The format has to be the one of this add-on.
fn check_format(format: &str) -> Result<(), RpcError> {
    if format == FORMAT {
        Ok(())
    } else {
        Err(invalid(format!("this add-on has no file format {:?}", sentence(format))))
    }
}

/// The reader: the open diagrams.
#[derive(Default)]
pub(crate) struct Reader {
    sessions: Mutex<BTreeMap<String, Arc<Mutex<Session>>>>,
}

impl Reader {
    fn map(&self) -> MutexGuard<'_, BTreeMap<String, Arc<Mutex<Session>>>> {
        locked(&self.sessions)
    }

    /// An error when the map has no room for a session of this id (a session that is replaced makes room).
    fn room_for(&self, id: &str) -> Result<(), RpcError> {
        let map = self.map();
        if map.len() >= MAX_SESSIONS && !map.contains_key(id) {
            return Err(internal(TOO_MANY));
        }
        Ok(())
    }

    fn find(&self, id: &str) -> Result<Arc<Mutex<Session>>, RpcError> {
        self.map().get(id).cloned().ok_or_else(|| invalid(NO_SESSION))
    }

    /// `diagram/open` (EXT-344): reads the file the host named in the input folder, keeps the parsed diagram and answers its pages. A session of the same id is replaced.
    pub(crate) fn open(&self, raw: Value, cancelled: &dyn Fn() -> bool) -> Result<Value, RpcError> {
        let req: DiagramOpen = params(raw)?;
        req.validate().map_err(invalid)?;
        check_format(&req.format)?;
        let (in_dir, out_dir) = (absolute("in_dir", &req.in_dir)?, absolute("out_dir", &req.out_dir)?);
        output::check_folder(&out_dir).map_err(internal)?;
        // (the old session of this id is dropped first, so its memory is free when the new file is read)
        self.map().remove(&req.session);
        self.room_for(&req.session)?;
        let limits = Limits::STANDARD;
        let bytes = if req.new { BLANK.to_vec() } else { read_input(&in_dir, &req.file, limits.file_bytes as u64).map_err(internal)? };
        let diagram = Diagram::read(&bytes, &limits).map_err(internal)?;
        let mut session = Session::new(diagram, out_dir);
        if req.editing {
            session.edit_from(&bytes);
        }
        drop(bytes);
        if cancelled() {
            return Err(internal(CANCELLED));
        }
        let opened = session.opened();
        opened.validate().map_err(internal)?;
        let answer = within_message(result(&opened)?)?;
        let mut map = self.map();
        if map.len() >= MAX_SESSIONS && !map.contains_key(&req.session) {
            return Err(internal(TOO_MANY));
        }
        map.insert(req.session, Arc::new(Mutex::new(session)));
        Ok(answer)
    }

    /// `diagram/page` (EXT-345): the display list of the page as a new file of the output folder, and its name.
    pub(crate) fn page(&self, raw: Value, cancelled: &dyn Fn() -> bool) -> Result<Value, RpcError> {
        let req: DiagramPage = params(raw)?;
        req.validate().map_err(invalid)?;
        let session = self.find(&req.session)?;
        let mut session = locked(&session);
        if !session.has_page(&req.page) {
            return Err(invalid("The diagram has no such page."));
        }
        let file = session.page(&req.page, cancelled).map_err(internal)?;
        file.validate().map_err(internal)?;
        within_message(result(&file)?)
    }

    /// `diagram/edit` (EXT-349): the ops change the diagram of the session, all or none.
    pub(crate) fn edit(&self, raw: Value, cancelled: &dyn Fn() -> bool) -> Result<Value, RpcError> {
        let req: DiagramEdit = params(raw)?;
        req.validate().map_err(invalid)?;
        let session = self.find(&req.session)?;
        let answer = locked(&session).edit(&req, cancelled).map_err(internal)?;
        answer.validate().map_err(internal)?;
        within_message(result(&answer)?)
    }

    /// `diagram/save` (EXT-350): the file of the diagram as a new file of the output folder.
    pub(crate) fn save(&self, raw: Value) -> Result<Value, RpcError> {
        let req: DiagramSave = params(raw)?;
        req.validate().map_err(invalid)?;
        let session = self.find(&req.session)?;
        let answer = locked(&session).save(&req).map_err(internal)?;
        answer.validate().map_err(internal)?;
        within_message(result(&answer)?)
    }

    /// `diagram/index` (EXT-363): the pages, texts and links of each file named, which need no session. A file that cannot be read has an error of its own.
    pub(crate) fn index(&self, raw: Value, cancelled: &dyn Fn() -> bool) -> Result<Value, RpcError> {
        let req: DiagramIndex = params(raw)?;
        req.validate().map_err(invalid)?;
        check_format(&req.format)?;
        let in_dir = absolute("in_dir", &req.in_dir)?;
        let mut seen = BTreeSet::new();
        let mut files = Vec::new();
        for name in req.files.iter().filter(|n| seen.insert(n.as_str())) {
            if cancelled() {
                return Err(internal(CANCELLED));
            }
            files.push(index_file(&in_dir, name, cancelled));
        }
        if cancelled() {
            return Err(internal(CANCELLED));
        }
        let answer = DiagramIndexed { files: fit_index(files) };
        answer.validate_for(&req).map_err(internal)?;
        within_message(result(&answer)?)
    }

    /// `diagram/close` (EXT-359): the session and its memory are dropped; the files of its output folder are the host's to remove.
    pub(crate) fn close(&self, raw: Value) -> Result<Value, RpcError> {
        let req: DiagramClose = params(raw)?;
        req.validate().map_err(invalid)?;
        let gone = self.map().remove(&req.session);
        gone.map(|_| json!({})).ok_or_else(|| invalid(NO_SESSION))
    }
}

/// The index of one file: its pages, or the sentence why it cannot be read. A file whose index the protocol would refuse is an error file.
fn index_file(dir: &Path, name: &str, cancelled: &dyn Fn() -> bool) -> IndexedFile {
    let failed = |why: String| IndexedFile { file: name.to_string(), pages: Vec::new(), error: Some(sentence(&why)) };
    let limits = Limits::STANDARD;
    let bytes = match read_input(dir, name, limits.file_bytes as u64) {
        Ok(bytes) => bytes,
        Err(why) => return failed(why),
    };
    let diagram = match Diagram::read(&bytes, &limits) {
        Ok(diagram) => diagram,
        Err(e) => return failed(e.to_string()),
    };
    drop(bytes);
    let mut one = DiagramIndexed { files: vec![IndexedFile { file: name.to_string(), pages: index_within(&diagram, &limits, MAX_ANSWER, cancelled), error: None }] };
    match (one.validate(), one.files.pop()) {
        (Ok(()), Some(file)) => file,
        _ => failed("The texts of this file cannot be indexed.".to_string()),
    }
}

impl Service for Reader {
    fn hello(&self) -> Hello {
        hello()
    }

    /// Called on the reader thread before the request's thread starts: a cancel that arrived earlier is forgotten, one that follows is kept.
    fn accept(&self, call: &Call) {
        call.out.clear_cancel(&cancel_key());
    }

    fn handle(&self, call: Call) -> Handled {
        let Call { method, params: body, out, .. } = call;
        let key = cancel_key();
        let cancelled = || out.is_cancelled(&key);
        let answer = match method.as_str() {
            DIAGRAM_OPEN => self.open(body, &cancelled),
            DIAGRAM_PAGE => self.page(body, &cancelled),
            DIAGRAM_INDEX => self.index(body, &cancelled),
            DIAGRAM_CLOSE => self.close(body),
            DIAGRAM_EDIT => self.edit(body, &cancelled),
            DIAGRAM_SAVE => self.save(body),
            other if LATER.contains(&other) => Err(RpcError::new(METHOD_NOT_FOUND, NOT_YET)),
            _ => return Handled::Unknown,
        };
        Handled::Answer(answer)
    }
}

/// Serve the host until it closes the connection. `reader` and `writer` are the helper's stdin and stdout, or the ends of an in-process pipe. The helper's working
/// directory is its own data folder (EXT-022); it keeps nothing there.
pub fn serve<R: Read + Send + 'static, W: Write + Send + 'static>(reader: R, writer: W) -> Result<(), String> {
    let out = Arc::new(threaded::Outbox::new(Box::new(writer)));
    let service = Arc::new(Reader::default());
    let options = Options { thread_name: "drawio-request".into(), stack_size: Some(STACK) };
    threaded::serve(reader, &out, &service, &options);
    Ok(())
}
