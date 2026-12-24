//! Why a call to a diagram helper gave no answer, in words a person can read (EXT-360). Every text of the add-on in it has gone through `remote_text` (EXT-017). A bad answer is an
//! error for the person and never a panic.

use crate::extension::engine::run::{inert, EngineError};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagramError {
    /// The helper did not start or did not say hello (it may not be confined on this system, EXT-359).
    Start(String),
    /// The helper does not speak the feature `diagrams`: the formats of its add-on are disabled (EXT-343).
    Feature(String),
    /// The file of the vault could not be read, or is over the limit of its format (EXT-360).
    File(String),
    /// A call took longer than its limit, also after the helper was started again (EXT-360).
    Timeout(String),
    /// The helper ended during a call, also after it was started again (EXT-360).
    Died(String),
    /// The helper answered with an error: its words (the file is damaged, a part is not supported).
    Helper(String),
    /// The helper's answer or its file did not pass the checks of the host (EXT-345, EXT-348).
    Rejected(String),
    /// A picture that was there is gone: the helper was started again or the diagram was opened again, which empties the session's output folder. Ask for the page again.
    Gone(String),
    /// The person cancelled.
    Cancelled,
    /// The session is closed, or the add-on ended before it answered.
    Closed,
}

impl fmt::Display for DiagramError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiagramError::Start(why) | DiagramError::Feature(why) | DiagramError::File(why) | DiagramError::Timeout(why) | DiagramError::Died(why) | DiagramError::Helper(why) | DiagramError::Rejected(why) | DiagramError::Gone(why) => {
                write!(f, "{why}")
            }
            DiagramError::Cancelled => write!(f, "Cancelled."),
            DiagramError::Closed => write!(f, "The diagram is closed."),
        }
    }
}

impl DiagramError {
    /// Whether the helper itself failed (did not start, did not answer in time, ended): the call may be tried once more with a helper that is started again (EXT-360). An answer that
    /// is an error, a file that fails the checks and a cancel are not failures of the helper.
    pub fn helper_failed(&self) -> bool {
        matches!(self, DiagramError::Start(_) | DiagramError::Timeout(_) | DiagramError::Died(_))
    }

    /// The same error with what the second attempt adds after its words: the add-on was started again and failed again.
    pub fn after_restart(self) -> DiagramError {
        let again = |why: String| format!("{why} It was started again and failed again.");
        match self {
            DiagramError::Start(why) => DiagramError::Start(again(why)),
            DiagramError::Timeout(why) => DiagramError::Timeout(again(why)),
            DiagramError::Died(why) => DiagramError::Died(again(why)),
            other => other,
        }
    }
}

impl From<EngineError> for DiagramError {
    /// What the shared wait of a helper (`Watch`) reports, in the words of this module.
    fn from(e: EngineError) -> DiagramError {
        match e {
            EngineError::Cancelled => DiagramError::Cancelled,
            EngineError::Limit(why) => DiagramError::Timeout(why),
            other => DiagramError::Start(other.to_string()),
        }
    }
}

/// An error of the helper as the person reads it.
pub fn helper_said(message: &str) -> DiagramError {
    DiagramError::Helper(inert(message))
}
