//! What a person changed at a server, kept on this computer until the server has it (EXT-584 to
//! EXT-592, ADR-0091 decision 6). Sending, the look at the server and the view are the caller's.
//! The module knows only opaque names and JSON values, and gets the folder and the time.
//!
//! ```text
//! <folder>/lock                          held by the one program that sends
//! <folder>/<owner>/<account>/<n>.json    one change
//!                            <n>.taken   empty: the number `n` is given
//! <folder>/trash/<owner>/<account>/      what the person discarded or put aside
//! ```
//!
//! The states, each step one atomic write (the table is `states::allowed`): `Waiting → Sending`
//! (before the first byte leaves) `→ Done | Waiting | Refused | Different | NotKnown`. What is
//! found as `Sending` at the start is `NotKnown`, which is never sent again before a look.
//!
//! Anyone may add and list. Every change of a file that is there needs the lock ([`Sender`]), reads
//! the file again and does nothing when it is not what the caller saw. Every write goes through
//! `fsutil`; nothing is removed but a change that is done and the empty number files.

mod files;
mod model;
mod sender;
mod states;
mod store;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_faults;
#[cfg(test)]
mod tests_states;

pub use model::{Change, Error, Listing, NewChange, Outcome, Reason, Refusal, State, Why};
#[cfg(test)]
pub use model::{Next, TakenBack, Unreadable, MAX_CHANGE, MAX_CHANGES, MAX_TEXT};
pub use sender::Sender;
pub use store::Store;
