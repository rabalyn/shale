//! `shale capture` without a running Shale (TPL-037): the capture is a window of the running Shale, so there is nothing to
//! do here but say so. With a running one the window runs it (`app/capture.rs`).

use super::{Failure, Outcome};
use crate::cli::exit::Exit;
use crate::cli::parse::Invocation;

/// No Shale is running (or `--instance never`): exit 5 and the way out.
pub fn without_window(_inv: &Invocation) -> Result<Outcome, Failure> {
    Err(Failure::new(Exit::NoInstance, "capture needs a running Shale, which shows the capture window: start Shale, or use --instance start"))
}
