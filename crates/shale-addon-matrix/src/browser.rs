//! The browser step of a sign-in (CHAT-210, EXT-168): the one thing the crate cannot do itself. The browser is the window's: it opens the address
//! and listens on a loopback address of this computer for the answer. [`Browser`] is that seam: in the protocol the step is `OpenUrlAndGive`, in
//! process a program may open the browser and listen itself.

use crate::net::BoxFuture;
use shale_source_protocol::{RedirectAnswer, RedirectGive};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

/// What a sign-in needs of the browser.
pub trait Browser: Send + Sync {
    /// The loopback address the browser will end at (`http://127.0.0.1:<port>/`), reserved for one sign-in: the SDK needs it before it makes
    /// the address to open, and the token exchange needs the same address again. Fails in words when none can be had.
    fn redirect_uri(&self) -> Result<String, String>;

    /// Open `url` (which holds the text `{state}` where the browser's answer carries its `state`) and wait until the browser ends at the reserved
    /// address. The answer holds the `give` (the OAuth `code` or the single sign-on `loginToken`) for the `state` that the program itself made
    /// and checked. Ends with the reason in words when the person says no, `cancel` is set or `timeout` passes.
    fn open_and_give<'a>(&'a self, url: String, give: RedirectGive, cancel: Arc<AtomicBool>, timeout: Duration) -> BoxFuture<'a, Result<RedirectAnswer, String>>;
}
