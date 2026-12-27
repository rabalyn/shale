//! The frame log (`--frame-log <file>`, PERF-081): how long every drawn frame took, one line of numbers each.
//!
//! The first line is `# shale-frame-log 1 clock=<monotonic|start> columns=start_ns,app_us,prev_frame_us`, then one line
//! `start_ns,app_us,prev_frame_us` per drawn frame:
//!
//! * `start_ns`: when Shale's `logic` of the frame began. On Linux (`clock=monotonic`) `CLOCK_MONOTONIC` in nanoseconds, the
//!   clock of `scripts/perf-window/xrig.c`; elsewhere (`clock=start`) nanoseconds since the log was opened.
//! * `app_us`: microseconds in Shale's own `logic` and `ui` (every egui pass of the frame added up).
//! * `prev_frame_us`: `eframe::Frame::info().cpu_usage`, about the frame **before** this one, empty when eframe has none.
//!   In eframe 0.37 (wgpu) it is the time from the start of that frame's run to after its painting: taking the input,
//!   `raw_input_hook`, `logic`, `ui`, the end of the egui pass, tessellation, texture upload, encoding the drawing commands and
//!   the window commands, without the waits eframe counts as vsync (`get_current_texture`, `queue.submit`, `present`).
//!
//! Lines are kept in memory and a writer thread writes them in batches (at most [`PERIOD`] after the first one of a batch), so
//! a killed program loses at most that much. The writer sleeps while nothing is drawn and never asks for a repaint. At most
//! [`MAX_PENDING`] lines wait; more are dropped and counted on stderr. Off, a call is one `Option` check.

use crate::{fsutil, jobs};
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

/// How long the writer gathers lines before it writes them.
const PERIOD: Duration = Duration::from_millis(500);

/// The most lines that wait to be written (far more than a window draws in [`PERIOD`]).
const MAX_PENDING: usize = 4096;

/// How long the end of the log waits for the writer.
const END_WAIT: Duration = Duration::from_secs(5);

#[cfg(target_os = "linux")]
mod clock {
    pub(super) const NAME: &str = "monotonic";

    /// `CLOCK_MONOTONIC`, as `scripts/perf-window/xrig.c` reads it.
    pub(super) struct Clock;

    impl Clock {
        pub(super) fn start() -> Clock {
            Clock
        }

        pub(super) fn now_ns(&self) -> u64 {
            // SAFETY: a `timespec` of zeros is a valid value of the plain C struct
            let mut t: libc::timespec = unsafe { std::mem::zeroed() };
            // SAFETY: the pointer is to a live `timespec`; CLOCK_MONOTONIC always exists on Linux
            unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
            t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod clock {
    use std::time::Instant;

    pub(super) const NAME: &str = "start";

    /// Time since the log was opened.
    pub(super) struct Clock(Instant);

    impl Clock {
        pub(super) fn start() -> Clock {
            Clock(Instant::now())
        }

        pub(super) fn now_ns(&self) -> u64 {
            u64::try_from(self.0.elapsed().as_nanos()).unwrap_or(u64::MAX)
        }
    }
}

/// One frame.
#[derive(Clone, Copy)]
struct Row {
    start_ns: u64,
    app_us: u64,
    prev_us: Option<u64>,
}

impl Row {
    fn line(&self) -> String {
        let prev = self.prev_us.map_or_else(String::new, |p| p.to_string());
        format!("{},{},{prev}\n", self.start_ns, self.app_us)
    }
}

fn header() -> String {
    format!("# shale-frame-log 1 clock={} columns=start_ns,app_us,prev_frame_us\n", clock::NAME)
}

/// The lines that wait for the writer.
#[derive(Default)]
struct Pending {
    rows: Vec<Row>,
    dropped: u64,
    stop: bool,
}

impl Pending {
    /// Takes `row` if there is room. `true` when it is the first one that waits: the writer is to be woken.
    fn push(&mut self, row: Row) -> bool {
        if self.rows.len() >= MAX_PENDING {
            self.dropped += 1;
            return false;
        }
        self.rows.push(row);
        self.rows.len() == 1
    }
}

type Shared = Arc<(Mutex<Pending>, Condvar)>;

/// The writer thread: sleeps until a line waits, gathers for [`PERIOD`], writes the batch; at the stop it writes the rest and ends.
fn write_batches(shared: &Shared, mut out: impl Write) {
    let (lock, wake) = &**shared;
    loop {
        let mut pending = lock.lock().unwrap_or_else(PoisonError::into_inner);
        while pending.rows.is_empty() && !pending.stop {
            pending = wake.wait(pending).unwrap_or_else(PoisonError::into_inner);
        }
        pending = wake.wait_timeout_while(pending, PERIOD, |p| !p.stop).unwrap_or_else(PoisonError::into_inner).0;
        let rows = std::mem::take(&mut pending.rows);
        let (stop, dropped) = (pending.stop, pending.dropped);
        drop(pending);
        let batch: String = rows.iter().map(Row::line).collect();
        if let Err(e) = out.write_all(batch.as_bytes()) {
            eprintln!("shale: --frame-log: could not write, the log ends here: {e}");
            return;
        }
        if stop {
            if dropped > 0 {
                eprintln!("shale: --frame-log: {dropped} frames are missing, the disk was too slow");
            }
            return;
        }
    }
}

/// A log that is on. Dropping it writes what waits.
struct Active {
    clock: clock::Clock,
    shared: Shared,
    done: Receiver<Result<(), String>>,
    /// when the frame that is being drawn began
    start_ns: u64,
    /// when its current egui pass began
    pass_ns: u64,
    /// the time of its earlier passes
    earlier_ns: u64,
    /// the last pass asked for another one of the same frame
    more_passes: bool,
}

impl Drop for Active {
    fn drop(&mut self) {
        let (lock, wake) = &*self.shared;
        lock.lock().unwrap_or_else(PoisonError::into_inner).stop = true;
        wake.notify_one();
        // the writer has ended, or it takes too long for the program to wait for
        let _ = self.done.recv_timeout(END_WAIT);
    }
}

/// The frame log of the window; the default is off.
#[derive(Default)]
pub(crate) struct FrameLog(Option<Box<Active>>);

impl FrameLog {
    /// A new log in the new file `path`; a file that is there is never touched.
    pub(crate) fn open(path: &Path) -> Result<FrameLog, String> {
        let refused = |e: std::io::Error| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!("--frame-log: {} exists already, give the name of a new file", path.display()),
            _ => format!("--frame-log: could not make {}: {e}", path.display()),
        };
        let full = std::path::absolute(path).map_err(refused)?;
        fsutil::create_new(&full, header().as_bytes()).map_err(refused)?;
        let file = fsutil::open_append(&full).map_err(refused)?;
        let shared = Shared::default();
        let writer = shared.clone();
        let done = jobs::spawn(move || write_batches(&writer, file), || {});
        Ok(FrameLog(Some(Box::new(Active { clock: clock::Clock::start(), shared, done, start_ns: 0, pass_ns: 0, earlier_ns: 0, more_passes: false }))))
    }

    /// At the start of `logic`. A pass without a frame (a hidden window) is forgotten by the next call.
    pub(crate) fn begin(&mut self) {
        let Some(log) = &mut self.0 else { return };
        log.pass_ns = log.clock.now_ns();
        if !log.more_passes {
            log.start_ns = log.pass_ns;
            log.earlier_ns = 0;
        }
    }

    /// At the end of `ui`: `more_passes` when egui runs this frame once more (then no line yet), `prev_secs` is eframe's
    /// `cpu_usage`.
    pub(crate) fn end(&mut self, more_passes: bool, prev_secs: Option<f32>) {
        let Some(log) = &mut self.0 else { return };
        log.earlier_ns += log.clock.now_ns().saturating_sub(log.pass_ns);
        log.more_passes = more_passes;
        if more_passes {
            return;
        }
        let row = Row { start_ns: log.start_ns, app_us: log.earlier_ns / 1000, prev_us: prev_secs.map(|s| (f64::from(s) * 1e6).round() as u64) };
        let (lock, wake) = &*log.shared;
        if lock.lock().unwrap_or_else(PoisonError::into_inner).push(row) {
            wake.notify_one();
        }
    }

    /// Writes what waits and turns the log off.
    pub(crate) fn finish(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(path: &Path) -> Vec<String> {
        std::fs::read_to_string(path).unwrap().lines().map(str::to_string).collect()
    }

    fn is_number(s: &str) -> bool {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
    }

    // spec: PERF-081
    #[test]
    fn perf_081_the_header_names_the_clock_and_a_line_is_three_columns() {
        let clock = if cfg!(target_os = "linux") { "monotonic" } else { "start" };
        assert_eq!(header(), format!("# shale-frame-log 1 clock={clock} columns=start_ns,app_us,prev_frame_us\n"));
        assert_eq!(Row { start_ns: 12, app_us: 34, prev_us: Some(56) }.line(), "12,34,56\n");
        assert_eq!(Row { start_ns: 12, app_us: 34, prev_us: None }.line(), "12,34,\n");
    }

    // spec: PERF-081
    #[test]
    fn perf_081_a_frame_is_one_line_of_numbers_and_the_rest_is_written_at_the_end() {
        let dir = test_dir::TestDir::new("frame-log");
        let path = dir.join("frames.log");
        let mut log = FrameLog::open(&path).unwrap();
        log.begin();
        log.end(false, None);
        // a frame of two passes
        log.begin();
        log.end(true, Some(0.001));
        log.begin();
        log.end(false, Some(0.002));
        // a pass without a frame leaves nothing
        log.begin();
        log.begin();
        log.end(false, Some(0.003));
        log.finish();
        let got = lines(&path);
        assert_eq!(got.len(), 4, "{got:?}");
        assert_eq!(got[0], header().trim_end());
        for (line, prev) in got[1..].iter().zip(["", "2000", "3000"]) {
            let cols: Vec<&str> = line.split(',').collect();
            assert_eq!(cols.len(), 3, "{line}");
            assert!(is_number(cols[0]) && is_number(cols[1]), "{line}");
            assert_eq!(cols[2], prev, "{line}");
        }
    }

    // spec: PERF-081
    #[test]
    fn perf_081_without_the_option_nothing_is_kept_or_made() {
        let mut log = FrameLog::default();
        log.begin();
        log.end(false, Some(0.001));
        assert!(log.0.is_none());
        log.finish();
    }

    // spec: PERF-081
    #[test]
    fn perf_081_a_file_that_is_there_is_refused_and_kept() {
        let dir = test_dir::TestDir::new("frame-log-there");
        let path = dir.join("frames.log");
        std::fs::write(&path, "mine").unwrap();
        let refused = FrameLog::open(&path).err().expect("refused");
        assert!(refused.contains("exists already"), "{refused}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
    }

    // spec: PERF-081
    #[test]
    fn perf_081_the_lines_that_wait_are_bounded() {
        let row = Row { start_ns: 1, app_us: 1, prev_us: None };
        let mut pending = Pending::default();
        assert!(pending.push(row), "the first one wakes the writer");
        for _ in 1..MAX_PENDING {
            assert!(!pending.push(row));
        }
        assert!(!pending.push(row));
        assert_eq!((pending.rows.len(), pending.dropped), (MAX_PENDING, 1));
    }
}
