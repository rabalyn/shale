//! The words of the views. Names from outside are content: made one line, never translated.

use crate::i18n::{self, tr, tr_args};
use crate::list_model::{Amount, AskFail, State, Status, Why};
use crate::remote_text::plain_name;
use crate::time::civil_from_days;

/// Any text from outside as one line without hidden characters; may be empty.
pub fn clean(text: &str) -> String {
    plain_name(text)
}

/// The name of an account, group, list, section or entry; one with nothing to read gets our words,
/// so that its row can be seen and reached.
pub fn name(text: &str) -> String {
    let cleaned = clean(text);
    if cleaned.is_empty() {
        tr("shared-lists-without-name")
    } else {
        cleaned
    }
}

/// The amount as shown: the number in the person's language, else the server's text, which may be empty.
pub fn amount(a: &Amount) -> String {
    match &a.number {
        Some((number, unit)) => i18n::amount(number, *unit),
        None => clean(&a.raw),
    }
}

/// The last second of the year 9999.
const LAST_SECOND: i64 = 253_402_300_799;

/// A time of the last reading, of adding or of finishing, in Unix seconds.
pub fn when(secs: i64) -> String {
    let secs = secs.clamp(0, LAST_SECOND);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let rest = secs.rem_euclid(86_400);
    i18n::moment(&format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest / 60 % 60, rest % 60))
}

/// The word of a state, for screen readers and the details.
pub fn state(state: State) -> String {
    match state {
        State::Open => tr("shared-lists-state-open"),
        State::Done => tr("shared-lists-state-done"),
        State::Unknown => tr("shared-lists-state-unknown"),
    }
}

/// The sign of a state.
pub fn sign(state: State) -> &'static str {
    match state {
        State::Open => "○",
        State::Done => "✓",
        State::Unknown => "?",
    }
}

/// The sentence of a reason; the server's own words stand behind the last one.
pub fn why(why: &Why) -> String {
    match why {
        Why::Offline => tr("shared-lists-why-offline"),
        Why::RefusedKey => tr("shared-lists-why-refused-key"),
        Why::Forbidden => tr("shared-lists-why-forbidden"),
        Why::Gone => tr("shared-lists-why-gone"),
        Why::TooOld => tr("shared-lists-why-too-old"),
        Why::TooNew => tr("shared-lists-why-too-new"),
        Why::NameTooLong => tr("shared-lists-why-name-too-long"),
        Why::AmountTooLong => tr("shared-lists-why-amount-too-long"),
        Why::NameNotClear => tr("shared-lists-why-name-not-clear"),
        Why::TooMany => tr("shared-lists-why-too-many"),
        Why::Other(words) if clean(words).is_empty() => tr("shared-lists-why-other"),
        Why::Other(words) => format!("{} {}", tr("shared-lists-why-other"), clean(words)),
    }
}

/// "Added by …" for an entry.
pub fn added_by(who: &str) -> String {
    tr_args("shared-lists-added-by", &[("who", &clean(who))])
}

/// The word of where a waiting change stands.
pub fn status(status: &Status) -> String {
    match status {
        Status::Waiting => tr("shared-lists-status-waiting"),
        Status::Sending => tr("shared-lists-status-sending"),
        Status::NotKnown { .. } => tr("shared-lists-status-not-known"),
        Status::Different { .. } | Status::Choose(_) => tr("shared-lists-status-changed"),
        Status::Refused(_) => tr("shared-lists-status-refused"),
        Status::OtherAddress => tr("shared-lists-status-other-address"),
    }
}

/// Why a request was not done.
pub fn refusal(why: &AskFail) -> String {
    match why {
        AskFail::NotWritable => tr("shared-lists-fail-not-writable"),
        AskFail::NotSaved(words) if clean(words).is_empty() => tr("shared-lists-fail-not-saved"),
        AskFail::NotSaved(words) => format!("{} {}", tr("shared-lists-fail-not-saved"), clean(words)),
        AskFail::Busy => tr("shared-lists-fail-busy"),
        AskFail::NotYet => tr("shared-lists-fail-not-yet"),
        AskFail::Gone => tr("shared-lists-fail-gone"),
        AskFail::Unreadable => tr("shared-lists-fail-unreadable"),
        AskFail::Invalid => tr("shared-lists-fail-invalid"),
        AskFail::NotPossible => tr("shared-lists-fail-not-possible"),
        AskFail::Full => tr("shared-lists-fail-full"),
        AskFail::NothingToUndo => tr("shared-lists-fail-nothing-to-undo"),
        AskFail::CannotFind => tr("shared-lists-fail-cannot-find"),
    }
}
