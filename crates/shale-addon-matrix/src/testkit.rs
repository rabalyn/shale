//! What the tests give the crate in place of a program (EXT-179): sessions in memory, no browser and the open network of this computer.

use crate::browser::Browser;
use crate::net::{BoxFuture, Network};
use crate::sessions::Handover;
use crate::Services;
use shale_source_protocol::{RedirectAnswer, RedirectGive};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

/// A browser that is not there: a test that signs in brings its own.
struct NoBrowser;

impl Browser for NoBrowser {
    fn redirect_uri(&self) -> Result<String, String> {
        Err("there is no browser in this test".to_string())
    }

    fn open_and_give<'a>(&'a self, _: String, _: RedirectGive, _: Arc<AtomicBool>, _: Duration) -> BoxFuture<'a, Result<RedirectAnswer, String>> {
        Box::pin(async { Err("there is no browser in this test".to_string()) })
    }
}

/// Sessions in memory that tell nobody, no browser, and the network that reaches this computer's pretend servers; the forwarder's folder is `dir`.
pub(crate) fn services(dir: &Path) -> Services {
    Services { sessions: Arc::new(Handover::new(Box::new(|_, _, _| {}))), browser: Arc::new(NoBrowser), net: Network::open(dir.to_path_buf()) }
}
