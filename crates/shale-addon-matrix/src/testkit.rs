//! What the tests give the crate in place of a program (EXT-179): sessions in memory, no browser and the open network of this computer.

use crate::browser::Browser;
use crate::net::{BoxFuture, Grants, Network, Redirect, Resolver, Route, SystemResolver};
use crate::sessions::{kept, Handover};
use crate::Services;
use shale_source_protocol::{RedirectAnswer, RedirectGive};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

/// A program that lets every host onto a list and answers every question about a redirect with no.
pub(crate) struct Refusing;

impl Grants for Refusing {
    fn allow<'a>(&'a self, _account: &'a str, _host: &'a str, _port: u16) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn redirect(&self, _account: &str, _from: (&str, u16), _host: &str, _port: u16, _with_body: bool) -> Redirect {
        Redirect::Refused("the person said no".to_string())
    }
}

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
    Services { sessions: Arc::new(Handover::new(Box::new(|_, _, _| kept()))), browser: Arc::new(NoBrowser), net: refusing_network(dir), records: records(dir) }
}

/// The two lists as files of `dir`, where a host would keep them.
pub(crate) fn records(dir: &Path) -> Arc<crate::records::FolderRecords> {
    Arc::new(crate::records::FolderRecords(dir.to_path_buf()))
}

/// The direct route to this computer's pretend servers, with the answer no to every redirect question.
pub(crate) fn refusing_network(dir: &Path) -> Network {
    Network::new(Route::Direct, Arc::new(Refusing), Arc::new(SystemResolver { local: true }) as Arc<dyn Resolver>, dir.to_path_buf())
}
