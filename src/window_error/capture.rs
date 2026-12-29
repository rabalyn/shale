//! The one error the window toolkit logs (BUILD-079). When the window or the graphics cannot be made, `eframe` only writes
//! `Exiting because of error: …` to the `log` crate and then ends its event loop with success. Shale installs a logger that keeps
//! that one record in memory and drops everything else, so `run_app` returning success can be told from a window that failed.
//! Nothing else in the tree sets a logger (checked for BUILD-079: no `env_logger`, and `tracing` has no `log` feature on).

use log::{Level, LevelFilter, Log, Metadata, Record};
use std::sync::Mutex;

/// What the window toolkit logs, before the error, when it ends the window because of an error (`eframe` `native/run.rs`).
const TOOLKIT_PREFIX: &str = "Exiting because of error: ";

/// Keeps the last fatal error of the window toolkit.
struct Keeper {
    last: Mutex<Option<String>>,
}

impl Keeper {
    const fn new() -> Keeper {
        Keeper { last: Mutex::new(None) }
    }

    /// The error that was kept, and forgets it.
    fn take(&self) -> Option<String> {
        self.last.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// An error-level record of the window toolkit is the one to keep; the toolkit logs other errors that are no reason to end.
fn is_fatal(level: Level, target: &str, text: &str) -> bool {
    level == Level::Error && (target == "eframe" || target.starts_with("eframe::")) && text.starts_with(TOOLKIT_PREFIX)
}

impl Log for Keeper {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() == Level::Error
    }

    fn log(&self, record: &Record) {
        let text = record.args().to_string();
        if self.enabled(record.metadata()) && is_fatal(record.level(), record.target(), &text) {
            let error = text.strip_prefix(TOOLKIT_PREFIX).unwrap_or(&text).to_string();
            *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
        }
    }

    fn flush(&self) {}
}

static KEEPER: Keeper = Keeper::new();

/// Installs the logger, before the window is made. A logger that is there already stays, and a failure of the window is then
/// found by its other signs only (BUILD-079).
pub fn install() {
    if log::set_logger(&KEEPER).is_ok() {
        log::set_max_level(LevelFilter::Error);
    }
}

/// The fatal error the window toolkit logged since [`install`], if any.
pub fn recorded() -> Option<String> {
    KEEPER.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log_one(keeper: &Keeper, level: Level, target: &str, text: &str) {
        keeper.log(&Record::builder().level(level).target(target).args(format_args!("{text}")).build());
    }

    // spec: BUILD-079
    #[test]
    fn build_079_the_logger_keeps_only_the_fatal_error_of_the_window_toolkit() {
        let keeper = Keeper::new();
        log_one(&keeper, Level::Error, "eframe::native::run", "Exiting because of error: WGPU error: no adapter");
        assert_eq!(keeper.take().as_deref(), Some("WGPU error: no adapter"), "the toolkit's own words, without its prefix");
        assert_eq!(keeper.take(), None, "taken once");
        // not the toolkit, not an error, not the fatal one: dropped
        log_one(&keeper, Level::Error, "wgpu_core::device", "Exiting because of error: x");
        log_one(&keeper, Level::Warn, "eframe::native::run", "Exiting because of error: x");
        log_one(&keeper, Level::Error, "eframe::native::wgpu_integration", "Failed to create window: x");
        log_one(&keeper, Level::Error, "eframe_other", "Exiting because of error: x");
        assert_eq!(keeper.take(), None);
        assert!(!keeper.enabled(&Metadata::builder().level(Level::Warn).target("eframe").build()), "only error level is asked for");
    }

    // spec: BUILD-079
    #[test]
    fn build_079_a_later_fatal_error_replaces_the_earlier_one() {
        let keeper = Keeper::new();
        log_one(&keeper, Level::Error, "eframe::native::run", "Exiting because of error: first");
        log_one(&keeper, Level::Error, "eframe", "Exiting because of error: second");
        assert_eq!(keeper.take().as_deref(), Some("second"));
    }
}
