//! A stream the host opened and signed in (EXT-042, `net/connect`): the host checks the grant, opens the connection
//! with TLS, logs in with the account's credentials and hands over the stream that is logged in. The sign-in itself is
//! the source's own code (`mail::host_connect` does IMAP), plugged in as a [`StreamLogin`], so that this module names no
//! source module (EXT-040). Here the stream is a Rust value; for the protocol it becomes a stream handle, and handing
//! that to another process (a socket, `SCM_RIGHTS`) is not built yet.

use super::Grant;
use std::io::{Read, Write};
use std::sync::Arc;

/// What a stream is for. Only IMAP is offered so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Imap,
}

/// An open connection that can be read and written.
pub trait Duplex: Read + Write + Send {}
impl<T: Read + Write + Send> Duplex for T {}

/// The stream as handed over.
pub type Stream = Box<dyn Duplex>;

/// Opens a connection to a granted server and signs in with credentials only the implementation holds.
pub trait StreamLogin: Send + Sync {
    fn open(&self, kind: Kind, host: &str, port: u16) -> Result<Stream, String>;
}

/// An account that streams can be opened for.
#[derive(Clone)]
pub struct StreamAccount {
    pub grant: Grant,
    pub login: Arc<dyn StreamLogin>,
}

/// Open a stream of `kind` to `host` and `port` for `account`: refused, with the reason, unless the grant has them.
pub fn open(account: &StreamAccount, kind: Kind, host: &str, port: u16) -> Result<Stream, String> {
    account.grant.check(host, port)?;
    account.login.open(kind, host, port)
}
