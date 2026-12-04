//! A stream the host opened and signed in (EXT-042, `net/connect`): the host checks the grant, opens the connection
//! with TLS, logs in with the account's credentials and hands over the stream that is logged in. The sign-in itself is
//! the source's own code (`mail::host_connect` does IMAP and SMTP), plugged in as a [`StreamLogin`], so that this module
//! names no source module (EXT-040). Here the stream is a Rust value; [`super::relay`] hands it to another process
//! (EXT-060).

use super::Grant;
use std::io::{self, Read, Write};
#[cfg(test)]
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

/// What a stream is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// TLS, signed in with `LOGIN` or `AUTHENTICATE XOAUTH2`.
    Imap,
    /// TLS or `STARTTLS` (the account's setting), signed in with `AUTH`; the stream is after the sign-in, so the
    /// extension says `EHLO` again if it wants the server's capabilities.
    Smtp,
    /// TLS from the first byte and no sign-in: a server that is not the account's own can be reached this way (a
    /// host of the manifest). Built for tests until the first extension runs.
    #[cfg(test)]
    Tls,
}

impl Kind {
    /// Whether the host signs in for this kind: then only the account's own server qualifies.
    pub fn signs_in(self) -> bool {
        match self {
            Kind::Imap | Kind::Smtp => true,
            #[cfg(test)]
            Kind::Tls => false,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Imap => "imap",
            Kind::Smtp => "smtp",
            #[cfg(test)]
            Kind::Tls => "tls",
        }
    }
}

/// An open connection that can be read and written, and whose reads can be made to give up after a while (the relay
/// reads from both ends in turn).
pub trait Duplex: Read + Write + Send {
    /// How long a read waits for data (`None`: for ever). A read that timed out leaves the stream good.
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()>;
}

#[cfg(test)]
impl Duplex for TcpStream {
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, t)
    }
}

/// The stream as handed over.
pub type Stream = Box<dyn Duplex>;

/// Opens a connection to a granted server and signs in with credentials only the implementation holds.
pub trait StreamLogin: Send + Sync {
    /// Whether this implementation opens streams of `kind`.
    fn offers(&self, kind: Kind) -> bool;
    fn open(&self, kind: Kind, host: &str, port: u16) -> Result<Stream, String>;
}

/// Several implementations as one: a kind goes to the first that offers it.
#[cfg(test)]
pub struct Logins(pub Vec<Arc<dyn StreamLogin>>);

#[cfg(test)]
impl StreamLogin for Logins {
    fn offers(&self, kind: Kind) -> bool {
        self.0.iter().any(|l| l.offers(kind))
    }

    fn open(&self, kind: Kind, host: &str, port: u16) -> Result<Stream, String> {
        match self.0.iter().find(|l| l.offers(kind)) {
            Some(l) => l.open(kind, host, port),
            None => Err(format!("this account has no {} connection", kind.name())),
        }
    }
}

/// An account that streams can be opened for.
#[derive(Clone)]
pub struct StreamAccount {
    pub grant: Grant,
    pub login: Arc<dyn StreamLogin>,
}

/// Open a stream of `kind` to `host` and `port` for `account`: refused, with the reason, unless the grant has them,
/// and a kind that signs in goes only to the account's own server (the host never signs in at a stranger's).
pub fn open(account: &StreamAccount, kind: Kind, host: &str, port: u16) -> Result<Stream, String> {
    account.grant.check(host, port)?;
    if kind.signs_in() && !account.grant.is_own(host, port) {
        return Err(format!("a {} connection signs in, and the host signs in only at the account's own server, not at {host}", kind.name()));
    }
    if !account.login.offers(kind) {
        return Err(format!("this account has no {} connection", kind.name()));
    }
    account.login.open(kind, host, port)
}
