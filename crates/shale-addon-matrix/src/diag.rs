//! What the helper tells about its own failures (#1360, EXT-285). The Matrix SDK reports the error of a failed sync request only to its
//! `tracing` log (the state of the room list service says "error" and nothing else), and the helper had no subscriber, so the reason was lost. [`install`]
//! sets a small one: a warning or an error of the SDK's sync code is written to **stderr** (the host keeps the helper's stderr in `<data>/shale/addon-logs/<id>/helper.log`,
//! EXT-286) and the last sync error is kept for the account's status line ([`last_sync_error`]). Everything is scrubbed first (`shale_source_protocol::scrub`):
//! no token, no password, no query of a URL.

use shale_source_protocol::scrub;
use std::fmt::Write as _;
use std::sync::Mutex;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

static LAST_SYNC_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// The reason of the last error of the SDK's sync code (scrubbed, one line, cut), if there was one in this process.
pub fn last_sync_error() -> Option<String> {
    LAST_SYNC_ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether a log line of this `target` is about the sync that the status line shows.
fn is_sync_target(target: &str) -> bool {
    target.starts_with("matrix_sdk_ui::sync_service") || target.starts_with("matrix_sdk::sliding_sync")
}

/// Takes the events of `matrix_sdk*` at warning and error level: nothing else is of interest, and no span is kept.
struct Printer;

impl Subscriber for Printer {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        // a level that is more important is smaller: ERROR < WARN
        metadata.is_event() && *metadata.level() <= Level::WARN && metadata.target().starts_with("matrix_sdk")
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        let meta = event.metadata();
        eprintln!("{}", line(meta.level(), meta.target(), &fields.0));
        if *meta.level() == Level::ERROR && is_sync_target(meta.target()) {
            *LAST_SYNC_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = Some(scrub::reason(&fields.0));
        }
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// The line that goes to stderr: scrubbed, and cut to a sane length.
fn line(level: &Level, target: &str, message: &str) -> String {
    scrub::cut(&scrub::scrub(&format!("{level} {target}: {message}")), 4096)
}

/// The text of an event: its message, then its other fields as `name=value`.
struct Fields(String);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            let _ = write!(self.0, "{value:?}");
        } else {
            let _ = write!(self.0, " {}={value:?}", field.name());
        }
    }
}

/// Install the subscriber for this process (the helper's `main`; a second call, or a process that has a subscriber, keeps the one there is).
pub fn install() {
    let _ = tracing::subscriber::set_global_default(Printer);
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-285
    #[test]
    fn ext_285_a_log_line_of_the_sdk_is_scrubbed_and_only_the_sync_targets_are_kept_for_the_status() {
        let l = line(&Level::ERROR, "matrix_sdk_ui::sync_service", "failed: GET https://hs.example.org/sync?access_token=syt_abc");
        assert_eq!(l, "ERROR matrix_sdk_ui::sync_service: failed: GET https://hs.example.org/sync?[hidden]");
        assert!(is_sync_target("matrix_sdk::sliding_sync::client") && is_sync_target("matrix_sdk_ui::sync_service"));
        assert!(!is_sync_target("matrix_sdk::encryption"));
        assert_eq!(scrub::cut(&"x".repeat(5000), 4096).chars().count(), 4096);
    }
}
