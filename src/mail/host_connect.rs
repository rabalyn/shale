//! The sign-ins of the host-opened streams (EXT-042, EXT-060, EXT-085): the host connects to the account's server, signs
//! in with the password or the OAuth token it holds, and hands over the stream that is logged in. An extension that reads
//! mail speaks IMAP on that stream and never sees the credentials; one that sends mail speaks SMTP after the sign-in. The
//! connection code is the mail client's own ([`Client::connect`] and [`Smtp::connect`], with their TLS rules and the
//! one retry with a fresh OAuth token); nothing here reads a password except through the same [`AuthFactory`] the mail
//! sync uses. The mail sync and the mail sender open their own connections the same way ([`open_imap`], [`open_smtp`]):
//! the stream comes from `connect::stream::open` for the account's own server and the client goes on over it, so the sync
//! and an extension share one path. A plain TLS stream for a host of the manifest reuses the same TLS setup and signs in
//! nowhere (tests only until an extension asks for it).

use crate::config::MailSecurity;
use crate::connect::stream::{self, Duplex, Kind, Stream, StreamAccount, StreamLogin};
use crate::connect::Grant;
#[cfg(test)]
use crate::mail::imap_client::{platform_tls_config, tcp_connect, test_tls_config, tls_stream};
use crate::mail::imap_client::{Client, ConnectSettings, ImapError, Io, Limits};
use crate::mail::imap_sync::{connect_with_retry, AuthFactory};
use crate::mail::smtp_client::{Smtp, SmtpError};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How the sign-in for a server at `host` and `port` is made.
pub type Factory = Arc<dyn Fn(&str, u16) -> Result<Arc<dyn AuthFactory>, String> + Send + Sync>;

/// The mail client's connection as a stream that a relay can read in turns.
struct Wired(Io);

impl Read for Wired {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Wired {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Duplex for Wired {
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        self.0.set_read_timeout(t).map_err(io::Error::other)
    }
}

pub struct ImapLogin {
    security: MailSecurity,
    limits: Limits,
    auth: Factory,
    /// The error of the last sign-in as the mail client made it: the stream trait carries words only, and the sync
    /// wants the kind (a refused sign-in is not a broken connection).
    failure: Mutex<Option<ImapError>>,
    /// Tests only: trust the pretend server's certificate in addition.
    #[cfg(test)]
    test_root: Option<rustls::pki_types::CertificateDer<'static>>,
}

impl ImapLogin {
    pub fn new(security: MailSecurity, limits: Limits, auth: Factory) -> ImapLogin {
        ImapLogin {
            security,
            limits,
            auth,
            failure: Mutex::new(None),
            #[cfg(test)]
            test_root: None,
        }
    }

    /// Tests: any sign-in, and the certificate of the pretend server.
    #[cfg(test)]
    pub fn with(security: MailSecurity, auth: Factory, test_root: rustls::pki_types::CertificateDer<'static>) -> ImapLogin {
        ImapLogin { test_root: Some(test_root), ..ImapLogin::new(security, Limits::default(), auth) }
    }

    /// The mail client's error of the last failed sign-in, once.
    pub(crate) fn take_failure(&self) -> Option<ImapError> {
        self.failure.lock().ok().and_then(|mut f| f.take())
    }

    fn connect(&self, host: &str, port: u16, addrs: &[IpAddr]) -> Result<Client, ImapError> {
        let settings = ConnectSettings { host: host.to_string(), port, security: self.security, limits: self.limits.clone() };
        let factory = (self.auth)(host, port).map_err(ImapError::Auth)?;
        connect_with_retry(factory.as_ref(), |a| {
            #[cfg(test)]
            if let Some(root) = &self.test_root {
                return Client::connect_test_at(&settings, addrs, root.clone(), a);
            }
            Client::connect_at(&settings, addrs, a)
        })
    }
}

impl StreamLogin for ImapLogin {
    fn offers(&self, kind: Kind) -> bool {
        kind == Kind::Imap
    }

    fn open(&self, kind: Kind, host: &str, port: u16, addrs: &[IpAddr]) -> Result<Stream, String> {
        if kind != Kind::Imap {
            return Err("this sign-in is for IMAP".into());
        }
        let fail = |e: ImapError| {
            let words = e.to_string();
            if let Ok(mut f) = self.failure.lock() {
                *f = Some(e);
            }
            words
        };
        let client = self.connect(host, port, addrs).map_err(fail)?;
        Ok(Box::new(Wired(client.into_stream().map_err(fail)?)))
    }
}

/// An IMAP client for the account's own server `settings.host`, over a stream that `connect::stream::open` opened and
/// signed in (EXT-085): the mail sync and an extension reach the server the same way. The errors are the mail client's
/// own kinds.
pub fn open_imap(settings: &ConnectSettings, auth: Arc<dyn AuthFactory>) -> Result<Client, ImapError> {
    let factory: Factory = Arc::new(move |_, _| Ok(auth.clone()));
    let login = Arc::new(ImapLogin::new(settings.security, settings.limits.clone(), factory));
    let account = StreamAccount { grant: Grant::new().own(&settings.host, &[settings.port]), login: login.clone(), who: format!("{}:{}", settings.host, settings.port) };
    let stream = stream::open(&account, Kind::Imap, &settings.host, settings.port).map_err(|words| login.take_failure().unwrap_or(ImapError::Connection(words)))?;
    Client::from_signed_in(stream, &settings.limits)
}

/// The SMTP sign-in: TLS or `STARTTLS` as the account says, `EHLO`, `AUTH`, with the mail sender's one retry on a refused
/// token; the stream comes back after the sign-in.
pub struct SmtpLogin {
    security: MailSecurity,
    limits: Limits,
    auth: Factory,
    /// The error of the last sign-in as the mail client made it (see [`ImapLogin`]).
    failure: Mutex<Option<SmtpError>>,
    /// Tests only: trust the pretend server's certificate in addition.
    #[cfg(test)]
    test_root: Option<rustls::pki_types::CertificateDer<'static>>,
}

impl SmtpLogin {
    pub fn new(security: MailSecurity, limits: Limits, auth: Factory) -> SmtpLogin {
        SmtpLogin {
            security,
            limits,
            auth,
            failure: Mutex::new(None),
            #[cfg(test)]
            test_root: None,
        }
    }

    /// Tests: any sign-in, and the certificate of the pretend server.
    #[cfg(test)]
    pub fn with(security: MailSecurity, auth: Factory, test_root: rustls::pki_types::CertificateDer<'static>) -> SmtpLogin {
        SmtpLogin { test_root: Some(test_root), ..SmtpLogin::new(security, Limits::default(), auth) }
    }

    /// The mail client's error of the last failed sign-in, once.
    pub(crate) fn take_failure(&self) -> Option<SmtpError> {
        self.failure.lock().ok().and_then(|mut f| f.take())
    }

    fn connect(&self, host: &str, port: u16, addrs: &[IpAddr]) -> Result<Smtp, SmtpError> {
        let settings = ConnectSettings { host: host.to_string(), port, security: self.security, limits: self.limits.clone() };
        let factory = (self.auth)(host, port).map_err(SmtpError::Auth)?;
        crate::mail::send::connect_with_retry(factory.as_ref(), |a| {
            #[cfg(test)]
            if let Some(root) = &self.test_root {
                return Smtp::connect_test_at(&settings, addrs, root.clone(), a);
            }
            Smtp::connect_at(&settings, addrs, a)
        })
    }
}

impl StreamLogin for SmtpLogin {
    fn offers(&self, kind: Kind) -> bool {
        kind == Kind::Smtp
    }

    fn open(&self, kind: Kind, host: &str, port: u16, addrs: &[IpAddr]) -> Result<Stream, String> {
        if kind != Kind::Smtp {
            return Err("this sign-in is for SMTP".into());
        }
        let fail = |e: SmtpError| {
            let words = e.to_string();
            if let Ok(mut f) = self.failure.lock() {
                *f = Some(e);
            }
            words
        };
        let smtp = self.connect(host, port, addrs).map_err(fail)?;
        Ok(Box::new(Wired(smtp.into_stream().map_err(fail)?)))
    }
}

/// An SMTP client for the account's own server, over a stream that `connect::stream::open` opened and signed in
/// (EXT-085); it says `EHLO` again, the capabilities did not travel with the stream. The errors are the mail client's
/// own kinds.
pub fn open_smtp(settings: &ConnectSettings, auth: Arc<dyn AuthFactory>) -> Result<Smtp, SmtpError> {
    let factory: Factory = Arc::new(move |_, _| Ok(auth.clone()));
    let login = Arc::new(SmtpLogin::new(settings.security, settings.limits.clone(), factory));
    let account = StreamAccount { grant: Grant::new().own(&settings.host, &[settings.port]), login: login.clone(), who: format!("{}:{}", settings.host, settings.port) };
    let stream = stream::open(&account, Kind::Smtp, &settings.host, settings.port).map_err(|words| login.take_failure().unwrap_or(SmtpError::Connection(words)))?;
    Smtp::from_signed_in(stream, settings)
}

/// TLS from the first byte and no sign-in, with the mail client's TLS rules (the system's certificate check).
#[cfg(test)]
pub struct TlsLogin {
    limits: Limits,
    /// Tests only: trust the pretend server's certificate in addition.
    test_root: Option<rustls::pki_types::CertificateDer<'static>>,
}

#[cfg(test)]
impl TlsLogin {
    /// Tests: the certificate of the pretend server.
    pub fn with(test_root: rustls::pki_types::CertificateDer<'static>) -> TlsLogin {
        TlsLogin { limits: Limits::default(), test_root: Some(test_root) }
    }
}

/// Runs the TLS handshake now, so that a certificate that is not trusted fails the connect and not the first read.
#[cfg(test)]
fn handshake(io: &mut Io) -> Result<(), ImapError> {
    if let Io::Tls(tls) = io {
        let tls = &mut **tls;
        while tls.conn.is_handshaking() {
            tls.conn.complete_io(&mut tls.sock).map_err(crate::mail::imap_client::io_error)?;
        }
    }
    Ok(())
}

#[cfg(test)]
impl StreamLogin for TlsLogin {
    fn offers(&self, kind: Kind) -> bool {
        kind == Kind::Tls
    }

    fn open(&self, kind: Kind, host: &str, port: u16, addrs: &[IpAddr]) -> Result<Stream, String> {
        if kind != Kind::Tls {
            return Err("this connection is for plain TLS".into());
        }
        let settings = ConnectSettings { host: host.to_string(), port, security: MailSecurity::ImplicitTls, limits: self.limits.clone() };
        let config = match &self.test_root {
            Some(root) => test_tls_config(root.clone()),
            None => platform_tls_config().map_err(|e| e.to_string())?,
        };
        let tcp = tcp_connect(&settings, addrs).map_err(|e| e.to_string())?;
        let mut io = tls_stream(config, host, tcp).map_err(|e| e.to_string())?;
        handshake(&mut io).map_err(|e| e.to_string())?;
        Ok(Box::new(Wired(io)))
    }
}
