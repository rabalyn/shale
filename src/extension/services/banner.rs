//! The banner of an extension that keeps crashing (EXT-002): what the UI shows from [`Status`]. The words are the
//! host's; the UI only draws them and calls [`Host::retry`](crate::extension::host::Host::retry) when the person
//! presses the button of a banner that [`Banner::can_retry`]. The editor never stops for an extension: a banner is
//! all that happens.

use crate::extension::host::Status;

/// A banner to draw above the views of an extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Banner {
    pub text: String,
    /// The banner has a Retry button (a crash loop does; a refused extension would be refused again).
    pub can_retry: bool,
}

/// The banner for an extension in `status`, called `name` in the person's words; none while it runs, starts, stops
/// quietly or is about to restart by itself.
pub fn banner(name: &str, status: &Status) -> Option<Banner> {
    match status {
        Status::CrashLoop => Some(Banner { text: format!("{name} keeps stopping and was switched off. Everything else keeps working; try again, or check for an update."), can_retry: true }),
        Status::Refused(why) => Some(Banner { text: format!("{name} was not started: {why}"), can_retry: false }),
        Status::Stopped | Status::Starting | Status::Running | Status::Restarting { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-002
    #[test]
    fn ext_002_only_a_crash_loop_and_a_refusal_have_a_banner_and_only_the_crash_loop_can_retry() {
        for quiet in [Status::Stopped, Status::Starting, Status::Running, Status::Restarting { attempt: 2 }] {
            assert_eq!(banner("Zammad", &quiet), None, "{quiet:?}");
        }
        let b = banner("Zammad", &Status::CrashLoop).unwrap();
        assert!(b.can_retry && b.text.starts_with("Zammad keeps stopping"), "{b:?}");
        let r = banner("Zammad", &Status::Refused("another id".into())).unwrap();
        assert!(!r.can_retry && r.text.contains("another id"), "{r:?}");
    }
}
