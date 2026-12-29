//! The recent actions (DEV-156): the last lines of the event log kept in memory, for a bug report. The ring is a sink of an
//! [`super::EventLog`] that has no content (DEV-135); it is never written to disk by Shale.

use serde::Deserialize;
use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Arc, Mutex};

/// The most event lines the ring keeps.
pub const MAX_LINES: usize = 300;

/// The ring keeps events of this many milliseconds of app time before the newest one, or before now.
pub const WINDOW_MS: u64 = 2 * 60 * 1000;

#[derive(Deserialize)]
struct At {
    ms: u64,
}

#[derive(Default)]
struct State {
    header: Option<String>,
    /// (app ms, line) of the events, oldest first
    lines: VecDeque<(u64, String)>,
    /// bytes of a line that is not complete yet
    partial: String,
}

impl State {
    fn push(&mut self, line: &str) {
        if let Ok(At { ms }) = serde_json::from_str::<At>(line) {
            self.lines.push_back((ms, line.to_string()));
            while self.lines.len() > MAX_LINES {
                self.lines.pop_front();
            }
            self.drop_older_than(ms);
        } else if self.header.is_none() {
            // the only line without a time is the header
            self.header = Some(line.to_string());
        }
    }

    /// Forget the events that are more than the window before `now`.
    fn drop_older_than(&mut self, now: u64) {
        while self.lines.front().is_some_and(|(ms, _)| ms.saturating_add(WINDOW_MS) < now) {
            self.lines.pop_front();
        }
    }
}

/// The lines kept, shared by the writer inside the log and the handle the app reads.
#[derive(Clone, Default)]
pub struct Ring(Arc<Mutex<State>>);

impl Ring {
    /// The writer the log writes its lines to.
    pub fn writer(&self) -> impl Write + Send + 'static {
        Writer(self.clone())
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The number of events kept (the header is no event).
    pub fn count(&self) -> usize {
        self.state().lines.len()
    }

    /// The header and the events of the last [`WINDOW_MS`] before `now_ms` as JSON Lines, or `None` while there is no event.
    pub fn text(&self, now_ms: u64) -> Option<String> {
        let mut s = self.state();
        s.drop_older_than(now_ms);
        if s.lines.is_empty() {
            return None;
        }
        let head = s.header.iter().map(String::as_str);
        let lines = s.lines.iter().map(|(_, l)| l.as_str());
        Some(head.chain(lines).collect::<Vec<_>>().join("\n"))
    }
}

struct Writer(Ring);

impl Write for Writer {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let mut s = self.0.state();
        s.partial.push_str(&String::from_utf8_lossy(data));
        while let Some(end) = s.partial.find('\n') {
            let line: String = s.partial.drain(..=end).collect();
            s.push(line.trim_end());
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
