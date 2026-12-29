//! A tiny diagram helper for the tests of the sessions (EXT-343 to EXT-345, EXT-359, EXT-360): an add-on `testboxes` that opens files of the made-up format `.boxes`, run in process over the
//! pipe transport. It speaks the protocol as a real helper does: it answers `hello`, `diagram/open`, `diagram/page` and `diagram/close`, remembers its sessions the way a helper process does
//! (a helper that is started again knows none), and records what the host handed it in a [`Seen`]. A [`Plan`] makes it hang or die at a call, and the script says what it leaves in the
//! output folder. No add-on of Shale is named here.
#![cfg(test)]

use super::formats::Format;
use super::service::{ClockMaker, Rules};
use super::testkit_boxes::Boxes;
use crate::extension::engine::call::MakeLauncher;
use crate::extension::engine::run::Clock;
use crate::extension::launch::{InProcessLauncher, Launcher};
use serde_json::json;
use shale_source_protocol::framing::{Message, Request, RpcError, METHOD_NOT_FOUND};
use shale_source_protocol::transport::PipeEndpoint;
use shale_source_protocol::{
    feature, methods, Capabilities, DiagramClose, DiagramEdit, DiagramEdited, DiagramIndex, DiagramIndexed, DiagramOpen, DiagramOpened, DiagramPage, DiagramPageFile, DiagramPageInfo, DiagramSave, DiagramSaved, DisplayItem, DisplayLayer,
    DisplayPage, ExtensionInfo, FileFormatDecl, FileFormatKind, FileFormatLimits, Hello, IndexedFile, IndexedPage, ItemKind, Picture, PictureMedia, ProtocolVersion, DIAGRAM_CLOSE, DIAGRAM_EDIT, DIAGRAM_INDEX, DIAGRAM_OPEN, DIAGRAM_PAGE,
    DIAGRAM_SAVE,
};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) const ADDON: &str = "testboxes";
pub(crate) const MAX_ITEMS: u64 = 100;

/// The format `testboxes/boxes`: `.boxes` and `.boxes.txt` (a read-only one when `read_only` says so), limited to 1 MiB, 10 pages and [`MAX_ITEMS`] items.
pub(crate) fn format(read_only: &[&str]) -> Format {
    format_of(ADDON, "boxes", &[".boxes", ".boxes.txt"], read_only)
}

pub(crate) fn format_of(addon: &str, id: &str, suffixes: &[&str], read_only: &[&str]) -> Format {
    let decl = FileFormatDecl {
        id: id.to_string(),
        name: "Test boxes".to_string(),
        kind: FileFormatKind::Diagram,
        suffixes: suffixes.iter().map(|s| (*s).to_string()).collect(),
        read_only_suffixes: read_only.iter().map(|s| (*s).to_string()).collect(),
        new_suffix: None,
        menu_label: None,
        external_name: None,
        xml_roots: Vec::new(),
        limits: FileFormatLimits { max_bytes: 1 << 20, max_pages: 10, max_items: MAX_ITEMS },
    };
    // (a manifest that asks for the network: the sandbox of a helper does not give it, EXT-359)
    Format { addon: addon.to_string(), addon_name: format!("Add-on {addon}"), version: "1.0.0".to_string(), decl, helper: PathBuf::new(), capabilities: Capabilities { network: true, ..Capabilities::default() }, on: true, disabled: None }
}

/// What the helper leaves for `diagram/page`.
#[derive(Clone)]
pub(crate) enum PageOut {
    /// A good page of one item, `page.json`.
    Good,
    /// A good page of this many items.
    Items(usize),
    /// The answer names this file instead of `page.json`.
    Named(String),
    /// These bytes as `page.json`, which the answer says are `declared` bytes (the real size when none).
    Bytes { bytes: Vec<u8>, declared: Option<u64> },
    /// `page.json` is a symbolic link to a good page that lies outside the session's folder.
    Link(PathBuf),
    /// The answer says the list is `declared` bytes and leaves no file.
    Declared(u64),
    /// A page of one item with the picture `pic.png` (these bytes). The helper writes the file only for the requests of the page whose number (1 for the first) is from `from` to `until`: any other
    /// request leaves it out, which the host sees as a picture that is gone (`DiagramError::Gone`).
    Picture { png: Vec<u8>, from: usize, until: usize },
    /// Like `Picture` with `from: 1`, but only the first request of the page writes the real picture: the later ones write bytes of the same size that are no picture (a file that changed).
    PictureThenGarbage { png: Vec<u8> },
}

/// What a call does instead of being answered.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Fault {
    /// It never answers; it answers pings and `tasks/cancel` and reads until the host ends it.
    Hang,
    /// The helper ends, as a crashed process does.
    Die,
    /// It waits for `tasks/cancel` and then does the call as it would have (the answer comes after the person has cancelled).
    AfterCancel,
}

/// What `diagram/index` answers (EXT-363).
#[derive(Clone)]
pub(crate) enum IndexOut {
    /// For each file asked: the pages the lines of its bytes make (a line `page:Name` begins a page, `link:target` is a link of the page, any other line a text), or the error `the file is
    /// damaged` for a file that holds `BAD`. A batch that holds a file that holds `CRASH` ends the helper before it answers.
    Lines,
    /// This JSON as the answer, whatever was asked (a hostile or a broken answer).
    Fixed(serde_json::Value),
}

#[derive(Clone)]
pub(crate) struct Script {
    pub features: Vec<&'static str>,
    /// The pages `diagram/open` lists, `(id, name)`.
    pub pages: Vec<(&'static str, &'static str)>,
    pub read_only: Option<&'static str>,
    pub notes: Vec<&'static str>,
    pub page: PageOut,
    /// `diagram/open` is answered with this error.
    pub open_error: Option<&'static str>,
    /// What `diagram/index` answers.
    pub index: IndexOut,
    /// The notes `diagram/page` gives with each page (what the add-on could not draw on it).
    pub page_notes: Vec<&'static str>,
    /// What `diagram/save` leaves for a file of boxes.
    pub save: SaveOut,
    /// The diagram `diagram/open` with `new` makes (EXT-514); `None`: the helper does not know the flag and reads the file, as an older add-on does.
    pub blank: Option<&'static [u8]>,
}

impl Default for Script {
    fn default() -> Script {
        Script {
            features: vec![feature::DIAGRAMS],
            pages: vec![("p1", "Page 1"), ("p2", "Page 2")],
            read_only: None,
            notes: Vec::new(),
            page: PageOut::Good,
            open_error: None,
            index: IndexOut::Lines,
            page_notes: Vec::new(),
            save: SaveOut::Good,
            blank: Some(b"boxes\n"),
        }
    }
}

/// What `diagram/save` answers for a file of boxes (the files that begin `boxes`, see [`super::testkit_boxes`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveOut {
    Good,
    /// A file the helper cannot open.
    Damaged,
    Empty,
    /// Larger than the limit of the format.
    TooBig,
    /// Without its last page.
    LostPage,
    /// Without the last item of the first page.
    LostItem,
    /// The file as it was opened: the changes are not in it.
    Stale,
    /// Without its comment lines, which no page shows.
    LostComment,
    /// Not the save but the edit drops an item it does not name.
    EditLosesItem,
}

/// The faults to come, in order: the first one whose method is the next one called (by any helper that is started) is used up by that call.
#[derive(Default)]
pub(crate) struct Plan(Mutex<VecDeque<(&'static str, Fault)>>);

impl Plan {
    pub(crate) fn new(faults: &[(&'static str, Fault)]) -> Arc<Plan> {
        Arc::new(Plan(Mutex::new(faults.iter().copied().collect())))
    }

    fn take(&self, method: &str) -> Option<Fault> {
        let mut queue = self.0.lock().unwrap();
        (queue.front().map(|(m, _)| *m) == Some(method)).then(|| queue.pop_front().map(|(_, f)| f)).flatten()
    }

    /// More faults, after the ones that are left.
    pub(crate) fn push(&self, faults: &[(&'static str, Fault)]) {
        self.0.lock().unwrap().extend(faults.iter().copied());
    }

    /// The faults that have not come are not coming.
    pub(crate) fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    /// The faults that have not come yet.
    pub(crate) fn left(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

/// One `diagram/open` as the helper got it, with the file it read from the input folder.
#[derive(Clone, Debug)]
pub(crate) struct OpenSeen {
    pub session: String,
    pub format: String,
    pub in_dir: PathBuf,
    pub out_dir: PathBuf,
    pub file: String,
    /// The bytes of the file in the input folder.
    pub bytes: Vec<u8>,
}

/// One `diagram/index` as the helper got it: the folder and, for each name asked, the bytes it found there.
#[derive(Clone, Debug)]
pub(crate) struct IndexSeen {
    pub format: String,
    pub in_dir: PathBuf,
    pub files: Vec<(String, Vec<u8>)>,
}

/// The capabilities of a launch, the paths it may read, the paths it may read and write.
pub type Confinement = (Capabilities, Vec<PathBuf>, Vec<PathBuf>);

/// What the helper saw and did, and what the host handed the launcher.
#[derive(Default)]
pub(crate) struct Seen {
    /// Every `diagram/index` the helpers got, in order.
    pub indexes: Mutex<Vec<IndexSeen>>,
    /// The calls of `diagram/page` (`page`) and `diagram/index` (`index`) in the order they were made.
    pub order: Mutex<Vec<&'static str>>,
    /// How many times the host asked for a launcher (a helper is started for each).
    pub made: AtomicUsize,
    /// How many helpers ran (their `hello` was asked).
    pub launches: AtomicUsize,
    /// How many helpers have ended.
    pub ended: AtomicUsize,
    pub opens: Mutex<Vec<OpenSeen>>,
    pub pages: Mutex<Vec<(String, String)>>,
    pub closes: Mutex<Vec<String>>,
    pub got_cancel: AtomicUsize,
    /// While set, `diagram/save` is not answered: a gate, so that a test sees what goes on meanwhile.
    pub hold_save: AtomicBool,
    /// The next `diagram/edit` is made and then answered with something that is not an answer.
    pub bad_edit_answer: AtomicBool,
    /// The calls of `diagram/edit` and of `diagram/save`.
    pub edits: AtomicUsize,
    pub saves: AtomicUsize,
    /// A call is hanging: the clock of the test starts to count.
    pub armed: AtomicBool,
    /// What the host handed the launcher: the capabilities, the paths it may read, the paths it may read and write.
    pub confinement: Mutex<Vec<Confinement>>,
}

impl Seen {
    pub(crate) fn opens(&self) -> Vec<OpenSeen> {
        self.opens.lock().unwrap().clone()
    }
}

/// The launcher the service makes helpers with: each call makes a new helper that knows no session, like a process that is started.
pub(crate) fn make(script: Script, plan: &Arc<Plan>, seen: &Arc<Seen>) -> MakeLauncher {
    let (plan, seen) = (Arc::clone(plan), Arc::clone(seen));
    Arc::new(move |_addon, _helper, caps, read, write| {
        seen.made.fetch_add(1, Ordering::SeqCst);
        // (the clock of the test stands still again until the new helper hangs)
        seen.armed.store(false, Ordering::SeqCst);
        seen.confinement.lock().unwrap().push((caps, read, write));
        let (script, plan, seen) = (script.clone(), Arc::clone(&plan), Arc::clone(&seen));
        let launcher: Box<dyn Launcher> = Box::new(InProcessLauncher::new(move |end| serve(end, &script, &plan, &seen)));
        Ok(launcher)
    })
}

/// A clock that counts instead of timing (DEV-130): it stands still until a call hangs, then each look at it is one more second.
pub(crate) struct Ticks {
    seen: Arc<Seen>,
    n: AtomicU64,
}

impl Clock for Ticks {
    fn elapsed(&self) -> Duration {
        if !self.seen.armed.load(Ordering::SeqCst) {
            return Duration::ZERO;
        }
        Duration::from_secs(self.n.fetch_add(1, Ordering::SeqCst))
    }
}

/// The clock of the tests, a new one for each call, and limits that fit it: a call may take 10 counted seconds, Cancel has a counted second.
pub(crate) fn clock(seen: &Arc<Seen>) -> (ClockMaker, Rules) {
    let seen = Arc::clone(seen);
    let maker: ClockMaker = Arc::new(move || Box::new(Ticks { seen: Arc::clone(&seen), n: AtomicU64::new(0) }) as Box<dyn Clock>);
    (maker, Rules { call: Duration::from_secs(10), cancel_grace: Duration::from_millis(500), superseded: u64::MAX })
}

/// A page of `n` items for the page `id`.
pub(crate) fn page_json(id: &str, n: usize) -> Vec<u8> {
    let mut page = DisplayPage { version: 1, id: id.to_string(), name: id.to_string(), size: [100.0, 100.0], background: None, layers: vec![DisplayLayer::new("l1", "Layer")], items: Vec::new() };
    page.items = (0..n).map(|i| DisplayItem::new(&format!("i{i}"), "l1", ItemKind::Shape, [0.0, 0.0, 10.0, 10.0])).collect();
    serde_json::to_vec(&page).unwrap()
}

/// A page of one picture item whose file is `pic.png` of `len` bytes.
pub(crate) fn page_with_picture(id: &str, len: u64) -> Vec<u8> {
    let mut page: DisplayPage = serde_json::from_slice(&page_json(id, 0)).unwrap();
    let mut item = DisplayItem::new("pic", "l1", ItemKind::Picture, [0.0, 0.0, 50.0, 50.0]);
    item.picture = Some(Picture { file: "pic.png".to_string(), bytes: len, media: PictureMedia::Png, rect: None });
    page.items.push(item);
    serde_json::to_vec(&page).unwrap()
}

struct Peer {
    end: PipeEndpoint,
}

impl Peer {
    fn send(&mut self, m: &Message) {
        let _ = self.end.send(m);
    }

    fn answer(&mut self, r: &Request, value: impl serde::Serialize) {
        self.send(&Message::ok(r.id.clone(), value));
    }

    fn refuse(&mut self, r: &Request, why: &str) {
        self.send(&Message::err(r.id.clone(), RpcError::new(-32000, why)));
    }

    /// Answers a request that is none of the diagram methods; `tasks/cancel` is counted.
    fn misc(&mut self, r: &Request, seen: &Seen) {
        match r.method.as_str() {
            methods::PING => self.answer(r, json!({})),
            methods::TASKS_CANCEL => {
                seen.got_cancel.fetch_add(1, Ordering::SeqCst);
                self.answer(r, json!({}));
            }
            other => self.send(&Message::err(r.id.clone(), RpcError::new(METHOD_NOT_FOUND, format!("no method {other}")))),
        }
    }

    /// Reads until `tasks/cancel` came; false when the host is gone.
    fn until_cancel(&mut self, seen: &Seen) -> bool {
        seen.armed.store(true, Ordering::SeqCst);
        while seen.got_cancel.load(Ordering::SeqCst) == 0 {
            match self.end.recv() {
                Ok(Some(Message::Request(r))) => self.misc(&r, seen),
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return false,
            }
        }
        true
    }

    /// Reads until the host ends the helper, answering pings and `tasks/cancel` only.
    fn hang(&mut self, seen: &Seen) {
        seen.armed.store(true, Ordering::SeqCst);
        while let Ok(Some(m)) = self.end.recv() {
            if let Message::Request(r) = m {
                self.misc(&r, seen);
            }
        }
    }
}

/// The folders of the sessions this helper has open.
type Open = HashMap<String, Session>;

struct Session {
    in_dir: PathBuf,
    out: PathBuf,
    boxes: Option<Boxes>,
}

fn on_open(peer: &mut Peer, r: &Request, script: &Script, seen: &Seen, open: &mut Open) {
    let Ok(p) = serde_json::from_value::<DiagramOpen>(r.params.clone()) else { return peer.refuse(r, "bad params") };
    let bytes = std::fs::read(Path::new(&p.in_dir).join(&p.file)).unwrap_or_default();
    seen.opens.lock().unwrap().push(OpenSeen { session: p.session.clone(), format: p.format.clone(), in_dir: p.in_dir.clone().into(), out_dir: p.out_dir.clone().into(), file: p.file.clone(), bytes });
    if let Some(why) = script.open_error {
        return peer.refuse(r, why);
    }
    let bytes = match script.blank.filter(|_| p.new) {
        Some(blank) => blank.to_vec(),
        None => std::fs::read(Path::new(&p.in_dir).join(&p.file)).unwrap_or_default(),
    };
    if p.new && bytes.is_empty() {
        return peer.refuse(r, "the file is empty");
    }
    if bytes.starts_with(b"damaged") {
        return peer.refuse(r, "the file is damaged");
    }
    let boxes = Boxes::parse(&bytes);
    let pages = match &boxes {
        Some(b) => b.pages(),
        None => script.pages.iter().map(|(id, name)| DiagramPageInfo { id: (*id).to_string(), name: (*name).to_string() }).collect(),
    };
    open.insert(p.session, Session { in_dir: p.in_dir.into(), out: p.out_dir.into(), boxes });
    let opened = DiagramOpened { pages, read_only: script.read_only.map(str::to_string), notes: script.notes.iter().map(|n| (*n).to_string()).collect(), revision: 1 };
    peer.answer(r, opened);
}

/// What `diagram/page` leaves in the output folder and answers.
fn on_page(peer: &mut Peer, r: &Request, script: &Script, seen: &Seen, open: &Open) {
    let Ok(p) = serde_json::from_value::<DiagramPage>(r.params.clone()) else { return peer.refuse(r, "bad params") };
    let Some(session) = open.get(&p.session) else { return peer.refuse(r, "unknown session") };
    let out = &session.out;
    seen.pages.lock().unwrap().push((p.session.clone(), p.page.clone()));
    seen.order.lock().unwrap().push("page");
    if let Some(boxes) = &session.boxes {
        let bytes = boxes.page_json(&p.page);
        std::fs::write(out.join("page.json"), &bytes).unwrap();
        return peer.answer(r, json!({"file": "page.json", "bytes": bytes.len(), "notes": []}));
    }
    let write = |name: &str, bytes: &[u8]| std::fs::write(out.join(name), bytes).unwrap();
    let file = match &script.page {
        PageOut::Good => {
            let bytes = page_json(&p.page, 1);
            write("page.json", &bytes);
            DiagramPageFile { file: "page.json".into(), bytes: bytes.len() as u64, notes: Vec::new() }
        }
        PageOut::Items(n) => {
            let bytes = page_json(&p.page, *n);
            write("page.json", &bytes);
            DiagramPageFile { file: "page.json".into(), bytes: bytes.len() as u64, notes: Vec::new() }
        }
        PageOut::Named(name) => {
            let bytes = page_json(&p.page, 1);
            write("page.json", &bytes);
            DiagramPageFile { file: name.clone(), bytes: bytes.len() as u64, notes: Vec::new() }
        }
        PageOut::Bytes { bytes, declared } => {
            write("page.json", bytes);
            DiagramPageFile { file: "page.json".into(), bytes: declared.unwrap_or(bytes.len() as u64), notes: Vec::new() }
        }
        PageOut::Link(target) => {
            let bytes = page_json(&p.page, 1);
            std::fs::write(target, &bytes).unwrap();
            let _ = std::fs::remove_file(out.join("page.json"));
            crate::fsutil::must_link(target, &out.join("page.json"));
            DiagramPageFile { file: "page.json".into(), bytes: bytes.len() as u64, notes: Vec::new() }
        }
        PageOut::Declared(n) => DiagramPageFile { file: "page.json".into(), bytes: *n, notes: Vec::new() },
        PageOut::PictureThenGarbage { png } => {
            let bytes = page_with_picture(&p.page, png.len() as u64);
            write("page.json", &bytes);
            let asked = seen.pages.lock().unwrap().iter().filter(|(_, page)| *page == p.page).count();
            write("pic.png", &if asked == 1 { png.clone() } else { vec![b'x'; png.len()] });
            DiagramPageFile { file: "page.json".into(), bytes: bytes.len() as u64, notes: Vec::new() }
        }
        PageOut::Picture { png, from, until } => {
            let bytes = page_with_picture(&p.page, png.len() as u64);
            write("page.json", &bytes);
            let asked = seen.pages.lock().unwrap().iter().filter(|(_, page)| *page == p.page).count();
            if (*from..=*until).contains(&asked) {
                write("pic.png", png);
            }
            DiagramPageFile { file: "page.json".into(), bytes: bytes.len() as u64, notes: Vec::new() }
        }
    };
    // (an answer that is not valid is sent as it is: the host's checks are what is tested)
    peer.answer(r, json!({"file": file.file, "bytes": file.bytes, "notes": script.page_notes}));
}

/// The index of the bytes of one file as [`IndexOut::Lines`] says.
fn indexed(name: &str, bytes: &[u8]) -> IndexedFile {
    let text = String::from_utf8_lossy(bytes);
    if text.trim() == "BAD" {
        return IndexedFile { file: name.to_string(), pages: Vec::new(), error: Some("the file is damaged".to_string()) };
    }
    let page = |id: usize, name: &str| IndexedPage { id: format!("p{id}"), name: name.to_string(), texts: Vec::new(), links: Vec::new() };
    let mut pages = vec![page(1, "Page 1")];
    for line in text.lines() {
        if let Some(title) = line.strip_prefix("page:") {
            if pages.len() == 1 && pages[0].texts.is_empty() && pages[0].links.is_empty() {
                pages[0].name = title.to_string();
            } else {
                pages.push(page(pages.len() + 1, title));
            }
        } else if let Some(page) = pages.last_mut() {
            match line.strip_prefix("link:") {
                Some(target) => page.links.push(target.to_string()),
                None => page.texts.push(line.to_string()),
            }
        }
    }
    IndexedFile { file: name.to_string(), pages, error: None }
}

/// `diagram/index`: records what was asked and answers as the script says; false when the helper ends instead (a file that holds `CRASH`).
fn on_index(peer: &mut Peer, r: &Request, script: &Script, seen: &Seen) -> bool {
    let Ok(p) = serde_json::from_value::<DiagramIndex>(r.params.clone()) else {
        peer.refuse(r, "bad params");
        return true;
    };
    let dir = PathBuf::from(&p.in_dir);
    let files: Vec<(String, Vec<u8>)> = p.files.iter().map(|name| (name.clone(), std::fs::read(dir.join(name)).unwrap_or_default())).collect();
    seen.indexes.lock().unwrap().push(IndexSeen { format: p.format.clone(), in_dir: dir, files: files.clone() });
    seen.order.lock().unwrap().push("index");
    if files.iter().any(|(_, bytes)| bytes == b"CRASH") {
        return false;
    }
    match &script.index {
        IndexOut::Lines => peer.answer(r, DiagramIndexed { files: files.iter().map(|(name, bytes)| indexed(name, bytes)).collect() }),
        IndexOut::Fixed(value) => peer.answer(r, value),
    }
    true
}

fn on_close(peer: &mut Peer, r: &Request, seen: &Seen, open: &mut Open) {
    if let Ok(p) = serde_json::from_value::<DiagramClose>(r.params.clone()) {
        open.remove(&p.session);
        seen.closes.lock().unwrap().push(p.session);
    }
    peer.answer(r, json!({}));
}

fn on_edit(peer: &mut Peer, r: &Request, script: &Script, seen: &Seen, open: &mut Open) {
    seen.edits.fetch_add(1, Ordering::SeqCst);
    let Ok(p) = serde_json::from_value::<DiagramEdit>(r.params.clone()) else { return peer.refuse(r, "bad params") };
    let Some(boxes) = open.get_mut(&p.session).and_then(|s| s.boxes.as_mut()) else { return peer.refuse(r, "unknown session") };
    if boxes.revision != p.revision {
        return peer.refuse(r, "another revision");
    }
    if script.save == SaveOut::EditLosesItem && boxes.revision == 1 {
        boxes.lose_an_item();
    }
    match boxes.apply(&p.ops) {
        Ok(_) if seen.bad_edit_answer.swap(false, Ordering::SeqCst) => peer.answer(r, json!({"bad": true})),
        Ok((inverse, removed)) => peer.answer(r, DiagramEdited { revision: boxes.revision, removed, inverse }),
        Err(why) => peer.refuse(r, why),
    }
}

fn on_save(peer: &mut Peer, r: &Request, script: &Script, seen: &Seen, open: &Open) {
    seen.saves.fetch_add(1, Ordering::SeqCst);
    while seen.hold_save.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(5));
    }
    let Ok(p) = serde_json::from_value::<DiagramSave>(r.params.clone()) else { return peer.refuse(r, "bad params") };
    let Some(session) = open.get(&p.session) else { return peer.refuse(r, "unknown session") };
    let Some(boxes) = &session.boxes else { return peer.refuse(r, "not a file of boxes") };
    let original = std::fs::read(session.in_dir.join("diagram.boxes")).unwrap_or_default();
    let bytes = boxes.save(script.save, original);
    std::fs::write(session.out.join("saved.boxes"), &bytes).unwrap();
    peer.answer(r, DiagramSaved { revision: p.revision, file: "saved.boxes".to_string(), bytes: bytes.len() as u64 });
}

fn serve(end: PipeEndpoint, script: &Script, plan: &Plan, seen: &Arc<Seen>) {
    let mut peer = Peer { end };
    let mut open = Open::new();
    while let Ok(Some(m)) = peer.end.recv() {
        let Message::Request(r) = m else { continue };
        match plan.take(&r.method) {
            Some(Fault::Hang) => {
                peer.hang(seen);
                break;
            }
            Some(Fault::Die) => break,
            Some(Fault::AfterCancel) if !peer.until_cancel(seen) => break,
            Some(Fault::AfterCancel) => {}
            None => {}
        }
        match r.method.as_str() {
            methods::HELLO => {
                seen.launches.fetch_add(1, Ordering::SeqCst);
                let mut hello = Hello::new(vec![ProtocolVersion::CURRENT], &script.features);
                hello.extension = Some(ExtensionInfo { id: ADDON.into(), version: "1".into(), manifest_hash: String::new() });
                peer.answer(&r, hello);
            }
            DIAGRAM_OPEN => on_open(&mut peer, &r, script, seen, &mut open),
            DIAGRAM_PAGE => on_page(&mut peer, &r, script, seen, &open),
            DIAGRAM_CLOSE => on_close(&mut peer, &r, seen, &mut open),
            DIAGRAM_EDIT => on_edit(&mut peer, &r, script, seen, &mut open),
            DIAGRAM_SAVE => on_save(&mut peer, &r, script, seen, &open),
            DIAGRAM_INDEX => {
                if !on_index(&mut peer, &r, script, seen) {
                    break;
                }
            }
            _ => peer.misc(&r, seen),
        }
    }
    seen.ended.fetch_add(1, Ordering::SeqCst);
}
