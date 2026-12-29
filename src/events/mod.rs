//! The UI event log `shale-events` version 1 (DEV-132 to DEV-137, #1261): what a run of Shale did, as JSON Lines.
//!
//! Line 1 is the header `{"format":"shale-events","version":1,"build":…,"meta":{…},"clock":"fake"|"real","content":false|true}`
//! (`meta` is the facts of [`crate::diag`]). Every other line is one event `{"f":<frame>,"ms":<app ms>,"kind":"…",…}` (the
//! kinds are in [`event::Event`]). The format is stable: a field or a kind may be added, none changes or goes.
//!
//! What may be written is an allow-list by construction (the types of [`event`]); text of a person has a field only in a run
//! that opted into content. While a secret is typed (`ShaleApp::input_is_secret`, SEC-009) the log keeps one `secret` marker
//! per frame and nothing else. The log is one small sub-state of the app: [`EventLog::record`] takes an event, and the sink is
//! any writer: a file, or the ring of [`ring`] that keeps the recent actions in memory (DEV-155, DEV-156). The app runs one log for
//! the file of a run and one for the ring, because the ring never has content, whatever the file has.

pub mod coverage;
pub mod dev;
pub mod event;
pub mod observe;
pub mod replay;
pub mod ring;
pub mod spans;

#[cfg(test)]
mod dev_tests;
#[cfg(test)]
mod replay_tests;
#[cfg(test)]
pub(crate) mod tests;

pub use event::{Event, Input};
pub use observe::Snapshot;

use crate::diag::Meta;
use serde::Serialize;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

/// Frames per second of the fake clock (the pace of a recording, DEV-019).
const FAKE_FPS: u64 = 30;

/// Lines held back until the header is written; more are dropped.
const QUEUE_MAX: usize = 10_000;

/// Who started the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// `--events` of a script run
    Script,
    /// the setting `input_log`
    InputLog,
    /// the setting `recent_actions`: the ring in memory
    Recent,
    /// `--dev`: the file of a developer run (DEV-150)
    Dev,
}

/// Where the lines go.
type Sink = Box<dyn Write + Send>;

#[derive(Serialize)]
struct Header<'a> {
    format: &'static str,
    version: u32,
    build: String,
    meta: &'a Meta,
    clock: &'static str,
    content: bool,
}

#[derive(Serialize)]
struct Line<'a> {
    f: u32,
    ms: u64,
    #[serde(flatten)]
    event: &'a Event,
}

/// The event log of a run: off until it is started.
#[derive(Default)]
pub struct EventLog {
    sink: Option<Sink>,
    owner: Option<Owner>,
    content: bool,
    /// the time of an event comes from the frame count, not from the wall clock
    fake_clock: bool,
    started: Option<Instant>,
    frame: u32,
    secret: bool,
    /// the frame of the last `secret` marker
    marked: Option<u32>,
    /// lines made before the header was written
    queue: Vec<String>,
    header_written: bool,
    observer: observe::Observer,
    /// the ring when the sink is one (DEV-156)
    ring: Option<ring::Ring>,
    /// the blind-spot counts of a `--dev` run (DEV-154)
    coverage: Option<coverage::Coverage>,
}

impl EventLog {
    /// Start the log into `sink`. The header follows with [`write_header`](Self::write_header); lines until then wait.
    pub fn start(&mut self, sink: Sink, owner: Owner, content: bool, fake_clock: bool) {
        *self = EventLog { sink: Some(sink), owner: Some(owner), content, fake_clock, started: Some(Instant::now()), ..EventLog::default() };
    }

    /// Start the log into a private file, empty. The file is then appended to, so that Clear of the data usage dialog (USE-016) can
    /// empty it while the log goes on.
    pub fn start_file(&mut self, path: &Path, owner: Owner, content: bool, fake_clock: bool) -> std::io::Result<()> {
        drop(crate::fsutil::open_private_log(path, false)?);
        let file = crate::fsutil::open_private_log(path, true)?;
        self.start(Box::new(file), owner, content, fake_clock);
        Ok(())
    }

    /// Start the log into a ring in memory, without content (DEV-156). `fake_clock` is for tests.
    pub fn start_ring(&mut self, fake_clock: bool) {
        let ring = ring::Ring::default();
        self.start(Box::new(ring.writer()), Owner::Recent, false, fake_clock);
        self.ring = Some(ring);
    }

    /// The header and the recent events as JSON Lines, exactly as they are copied; `None` while there is no event or no ring.
    pub fn recent_text(&self) -> Option<String> {
        self.ring.as_ref()?.text(self.ms())
    }

    /// How many events the ring holds now.
    pub fn recent_len(&self) -> usize {
        self.ring.as_ref().map_or(0, ring::Ring::count)
    }

    /// Start the log of a `--dev` run (DEV-150, DEV-151): a new private file `path`, which stops growing at `cap` bytes, with the
    /// blind-spot counts of DEV-154 on.
    pub fn start_dev_file(&mut self, path: &Path, content: bool, cap: u64) -> std::io::Result<()> {
        let file = crate::fsutil::open_private_log(path, false)?;
        self.start(Box::new(dev::CappedWriter::new(file, cap)), Owner::Dev, content, false);
        self.coverage = Some(coverage::Coverage::new(content));
        Ok(())
    }

    /// End of a `--dev` run: write the blind-spot event (DEV-154) as the last line and give its report, or `None` for any other log.
    pub fn finish_coverage(&mut self) -> Option<coverage::Report> {
        let report = self.coverage.take()?.report();
        self.emit(&report.event());
        Some(report)
    }

    pub fn stop(&mut self) {
        *self = EventLog::default();
    }

    pub fn is_on(&self) -> bool {
        self.sink.is_some()
    }

    pub fn owner(&self) -> Option<Owner> {
        self.owner
    }

    /// Does the run keep text of a person?
    pub fn content(&self) -> bool {
        self.content
    }

    pub fn needs_header(&self) -> bool {
        self.sink.is_some() && !self.header_written
    }

    /// Write line 1 with the facts of this run, then the lines that waited.
    pub fn write_header(&mut self, meta: &Meta) {
        let header = Header { format: "shale-events", version: 1, build: crate::config::build_stamp(), meta, clock: if self.fake_clock { "fake" } else { "real" }, content: self.content };
        self.header_written = true;
        if let Ok(line) = serde_json::to_string(&header) {
            self.write_line(&line);
        }
        for line in std::mem::take(&mut self.queue) {
            self.write_line(&line);
        }
    }

    /// The frame the next events belong to.
    pub fn set_frame(&mut self, frame: u32) {
        self.frame = frame;
        if let Some(c) = self.coverage.as_mut() {
            c.advance(frame);
        }
    }

    /// A secret is typed now (SEC-009): [`record`](Self::record) keeps a marker instead of any event.
    pub fn set_secret(&mut self, secret: bool) {
        self.secret = secret;
    }

    /// Is a secret typed now (as the window said at the start of this frame)?
    pub fn is_secret(&self) -> bool {
        self.secret
    }

    /// Log `event`. While a secret is typed only one `secret` marker per frame is written.
    pub fn record(&mut self, event: Event) {
        if self.sink.is_none() {
            return;
        }
        if !self.secret {
            return self.emit(&event);
        }
        if self.marked != Some(self.frame) {
            self.marked = Some(self.frame);
            self.emit(&Event::Secret);
        }
    }

    /// Log what the window shows now, as far as it differs from before. Nothing while a secret is typed: the changes are
    /// logged when it is over.
    pub fn observe(&mut self, now: Snapshot) {
        if self.sink.is_none() || self.secret {
            return;
        }
        for event in self.observer.changes(now, self.content) {
            self.record(event);
        }
    }

    fn ms(&self) -> u64 {
        if self.fake_clock {
            u64::from(self.frame) * 1000 / FAKE_FPS
        } else {
            self.started.map_or(0, |s| u64::try_from(s.elapsed().as_millis()).unwrap_or(u64::MAX))
        }
    }

    fn emit(&mut self, event: &Event) {
        if let Some(c) = self.coverage.as_mut() {
            c.note(self.frame, event);
        }
        let Ok(line) = serde_json::to_string(&Line { f: self.frame, ms: self.ms(), event }) else { return };
        if self.header_written {
            self.write_line(&line);
        } else if self.queue.len() < QUEUE_MAX {
            self.queue.push(line);
        }
    }

    fn write_line(&mut self, line: &str) {
        let Some(sink) = self.sink.as_mut() else { return };
        if let Err(e) = writeln!(sink, "{line}") {
            eprintln!("shale: the event log stopped: {e}");
            self.sink = None;
        }
    }
}
