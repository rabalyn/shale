//! A stream the host opened and signed in (EXT-042, `net/connect`): the host checks the grant, opens the connection
//! with TLS, logs in with the account's credentials and hands over the stream that is logged in. The sign-in itself is
//! the source's own code (`mail::host_connect` does IMAP and SMTP), plugged in as a [`StreamLogin`], so that this module
//! names no source module (EXT-040). Here the stream is a Rust value; [`super::relay`] hands it to another process
//! (EXT-060).

use super::stream_log::Logged;
use super::Grant;
use crate::netguard;
use std::io::{self, Read, Write};
use std::net::IpAddr;
#[cfg(test)]
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What a stream is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// TLS, signed in with `LOGIN` or `AUTHENTICATE XOAUTH2`.
    Imap,
    /// TLS or `STARTTLS` (the account's setting), signed in with `AUTH`; the stream is after the sign-in, so the
    /// extension says `EHLO` again if it wants the server's capabilities.
    Smtp,
    /// TLS from the first byte and no sign-in: a server that is not the account's own can be reached this way (a
    /// host of the manifest).
    Tls,
}

impl Kind {
    /// Whether the host signs in for this kind: then only the account's own server qualifies.
    pub fn signs_in(self) -> bool {
        match self {
            Kind::Imap | Kind::Smtp => true,
            Kind::Tls => false,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Imap => "imap",
            Kind::Smtp => "smtp",
            Kind::Tls => "tls",
        }
    }
}

/// An open connection that can be read and written, and whose reads can be made to give up after a while (the relay
/// reads from both ends in turn).
pub trait Duplex: Read + Write + Send {
    /// How long a read waits for data (`None`: for ever). A read that timed out leaves the stream good.
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()>;

    /// The relay closes the stream because of a limit (the words say which): the connection log says so (SEC-077). Nothing
    /// to do for a stream that logs nothing.
    fn limited(&mut self, _why: &str) {}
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
    /// Connect to exactly `addrs`, the addresses of `host` that the host resolved and checked (SEC-066), and use the name
    /// `host` for the certificate only; the implementation looks nothing up itself.
    fn open(&self, kind: Kind, host: &str, port: u16, addrs: &[IpAddr]) -> Result<Stream, String>;
}

/// Several implementations as one: a kind goes to the first that offers it.
#[cfg(test)]
pub struct Logins(pub Vec<Arc<dyn StreamLogin>>);

#[cfg(test)]
impl StreamLogin for Logins {
    fn offers(&self, kind: Kind) -> bool {
        self.0.iter().any(|l| l.offers(kind))
    }

    fn open(&self, kind: Kind, host: &str, port: u16, addrs: &[IpAddr]) -> Result<Stream, String> {
        match self.0.iter().find(|l| l.offers(kind)) {
            Some(l) => l.open(kind, host, port, addrs),
            None => Err(format!("this account has no {} connection", kind.name())),
        }
    }
}

/// An account that streams can be opened for.
#[derive(Clone)]
pub struct StreamAccount {
    pub grant: Grant,
    pub login: Arc<dyn StreamLogin>,
    /// Who the connection log names for this account's streams (SEC-077): the connector key, `addon/<id>/<account>` for an
    /// extension's account.
    pub who: String,
}

/// The addresses a connection to `host` and `port` goes to, resolved once (SEC-066): the account's own server may be
/// on this computer or its network (SEC-060); any other host is a stranger's, and every address of its name must be
/// public (SEC-050), so a name that leads inside is refused before anything is sent. The connection is made to these
/// addresses and no other, so a second lookup cannot lead somewhere else.
fn checked_addresses(account: &StreamAccount, host: &str, port: u16) -> Result<Vec<IpAddr>, String> {
    if account.grant.is_own(host, port) || !netguard::enforced() {
        let addrs = netguard::own_addresses(host, port, &netguard::system_resolve)?;
        return if addrs.is_empty() { Err(format!("the server name {host} could not be found — check the address and your network")) } else { Ok(addrs) };
    }
    netguard::pin_public(host, port, &netguard::system_resolve)
}

/// Open a stream of `kind` to `host` and `port` for `account`: refused, with the reason, unless the grant has them,
/// and a kind that signs in goes only to the account's own server (the host never signs in at a stranger's). The name is
/// resolved here, once, and checked ([`checked_addresses`]); the connection goes to those addresses. A refusal is a line
/// of the connection log; an open stream writes its line when it ends ([`super::stream_log`], SEC-077).
pub fn open(account: &StreamAccount, kind: Kind, host: &str, port: u16) -> Result<Stream, String> {
    let started = Instant::now();
    match open_checked(account, kind, host, port) {
        Ok(stream) => Ok(Box::new(Logged::new(stream, &account.who, host, port))),
        Err(why) => {
            crate::connlog::record(&crate::connlog::Line { who: &account.who, host, port, verdict: crate::connlog::Verdict::Refused(why.clone()), sent: 0, received: 0, duration: started.elapsed() });
            Err(why)
        }
    }
}

fn open_checked(account: &StreamAccount, kind: Kind, host: &str, port: u16) -> Result<Stream, String> {
    account.grant.check(host, port)?;
    if kind.signs_in() && !account.grant.is_own(host, port) {
        return Err(format!("a {} connection signs in, and the host signs in only at the account's own server, not at {host}", kind.name()));
    }
    if !account.login.offers(kind) {
        return Err(format!("this account has no {} connection", kind.name()));
    }
    let addrs = checked_addresses(account, host, port)?;
    account.login.open(kind, host, port, &addrs)
}
