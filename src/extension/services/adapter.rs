//! The adapter for the previous protocol major (EXT-006): inside a major only additive changes are made, each major is
//! a frozen snapshot in the crate, and the host keeps an adapter that translates the previous major's messages to the
//! current one and back, for 12 months or two Shale minors, whichever is longer, with a deprecation warning.
//!
//! There is only one major so far (`v1`), so there is no previous major to adapt yet: this is the mechanism, ready for
//! the day `v2` exists. An [`Adapter`] translates one message at a time; [`Adapters`] holds them by major and decides
//! what to do with what two `hello`s agreed on; [`support_ends`] is the 12 months or two minors rule. Where the
//! supervisor puts an adapter between the link and the host (and offers its major in `hello`) is written with the first
//! adapter, because what it must translate is not known before.

use shale_source_protocol::framing::Message;
use shale_source_protocol::{Negotiated, ProtocolVersion};

/// One day, in seconds.
const DAY: i64 = 86_400;
/// How long a replaced major is adapted at least, in days (12 months).
pub const MIN_DAYS: i64 = 365;
/// How many Shale minors a replaced major is adapted at least.
pub const MIN_MINORS: u32 = 2;

/// Translates between the current major and an older one.
pub trait Adapter: Send + Sync {
    /// The older major's version this adapter speaks (the highest minor of it).
    fn version(&self) -> ProtocolVersion;
    /// A message the extension (speaking the older major) sent, as the current major.
    fn up(&self, message: Message) -> Message;
    /// A message the host (the current major) sends, as the older major.
    fn down(&self, message: Message) -> Message;
}

/// What to do with an extension, given what its `hello` agreed on.
pub enum Choice<'a> {
    /// It speaks the current major: nothing is translated.
    Current,
    /// It speaks an older major the host still adapts.
    Adapted(&'a dyn Adapter),
    /// It speaks a major that is neither current nor adapted.
    Unsupported,
}

/// The adapters the host keeps, one per older major.
#[derive(Default)]
pub struct Adapters {
    list: Vec<Box<dyn Adapter>>,
}

impl Adapters {
    pub fn new() -> Adapters {
        Adapters::default()
    }

    /// Keeps `adapter`; a second one for the same major is never chosen.
    pub fn with(mut self, adapter: impl Adapter + 'static) -> Adapters {
        self.list.push(Box::new(adapter));
        self
    }

    /// The versions the host offers in its `hello`: the current one and the older ones it adapts.
    pub fn offered(&self) -> Vec<ProtocolVersion> {
        std::iter::once(ProtocolVersion::CURRENT).chain(self.list.iter().map(|a| a.version())).collect()
    }

    /// What the agreed version means for the host.
    pub fn choose(&self, agreed: &Negotiated) -> Choice<'_> {
        if agreed.version.major == ProtocolVersion::CURRENT.major {
            return Choice::Current;
        }
        match self.list.iter().find(|a| a.version().major == agreed.version.major) {
            Some(a) => Choice::Adapted(a.as_ref()),
            None => Choice::Unsupported,
        }
    }
}

/// The deprecation warning for an extension that still speaks an older major.
pub fn deprecation(extension: &str, speaks: ProtocolVersion) -> String {
    format!("{extension} speaks protocol {speaks}, which Shale only translates for a limited time. Update the extension.")
}

/// Whether the host still adapts a major that was replaced on `replaced_on` (seconds since 1970): it does until a year
/// has passed since then and at least two Shale minors have been released since then, so whichever takes longer wins.
pub fn support_ends(replaced_on: i64, now: i64, minors_since: u32) -> bool {
    now.saturating_sub(replaced_on) >= MIN_DAYS * DAY && minors_since >= MIN_MINORS
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use shale_source_protocol::framing::{Notification, Request};
    use shale_source_protocol::methods;

    /// A stand-in for a previous major whose only difference is two method names.
    struct Renamed;

    fn rename(from: &str, to: &str, message: Message) -> Message {
        match message {
            Message::Notification(n) if n.method == from => Message::Notification(Notification { method: to.into(), ..n }),
            Message::Request(r) if r.method == from => Message::Request(Request { method: to.into(), ..r }),
            other => other,
        }
    }

    impl Adapter for Renamed {
        fn version(&self) -> ProtocolVersion {
            ProtocolVersion::new(0, 9)
        }

        fn up(&self, message: Message) -> Message {
            rename("batch", methods::CHANGES, message)
        }

        fn down(&self, message: Message) -> Message {
            rename(methods::SYNC, "pull", message)
        }
    }

    fn agreed(major: u32) -> Negotiated {
        Negotiated { version: ProtocolVersion::new(major, 0), features: vec![] }
    }

    // spec: EXT-006
    #[test]
    fn ext_006_the_host_offers_the_older_majors_it_adapts_and_chooses_by_the_agreed_major() {
        let none = Adapters::new();
        assert_eq!(none.offered(), [ProtocolVersion::CURRENT]);
        assert!(matches!(none.choose(&agreed(ProtocolVersion::CURRENT.major)), Choice::Current));
        assert!(matches!(none.choose(&agreed(0)), Choice::Unsupported));
        let with = Adapters::new().with(Renamed);
        assert_eq!(with.offered(), [ProtocolVersion::CURRENT, ProtocolVersion::new(0, 9)]);
        assert!(matches!(with.choose(&agreed(ProtocolVersion::CURRENT.major)), Choice::Current));
        assert!(matches!(with.choose(&agreed(0)), Choice::Adapted(a) if a.version() == ProtocolVersion::new(0, 9)));
        assert!(matches!(with.choose(&agreed(7)), Choice::Unsupported), "a major that is neither current nor adapted");
    }

    // spec: EXT-006
    #[test]
    fn ext_006_an_adapter_translates_each_way_and_leaves_the_rest_alone() {
        let a = Renamed;
        let old = Message::notification("batch", json!({"account": "a"}));
        let Message::Notification(n) = a.up(old) else { panic!("a notification") };
        assert_eq!((n.method.as_str(), n.params), (methods::CHANGES, json!({"account": "a"})));
        let Message::Request(r) = a.down(Message::request(5, methods::SYNC, json!({"x": 1}))) else { panic!("a request") };
        assert_eq!((r.method.as_str(), r.params), ("pull", json!({"x": 1})));
        // another method and an answer pass unchanged
        let other = Message::notification(methods::NOTIFY, json!({}));
        assert_eq!(a.up(other.clone()), other);
        let answer = Message::ok(shale_source_protocol::framing::Id::Number(5), json!(1));
        assert_eq!(a.down(answer.clone()), answer);
    }

    // spec: EXT-006
    #[test]
    fn ext_006_a_replaced_major_is_adapted_for_a_year_and_two_minors_whichever_is_longer() {
        let day = 86_400;
        let t0 = 1_800_000_000;
        assert!(!support_ends(t0, t0 + 400 * day, 1), "a year has passed but only one minor: still adapted");
        assert!(!support_ends(t0, t0 + 100 * day, 5), "five minors but not a year: still adapted");
        assert!(!support_ends(t0, t0 + 364 * day, 2));
        assert!(support_ends(t0, t0 + 365 * day, 2), "a year and two minors: over");
        assert!(!support_ends(t0, t0 - day, 9), "a clock that went back does not end it");
        assert!(deprecation("Zammad", ProtocolVersion::new(0, 9)).contains("Zammad speaks protocol 0.9"));
    }
}
