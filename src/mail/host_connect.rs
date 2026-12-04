//! The sign-ins of the host-opened streams (EXT-042, EXT-060): the host connects to the account's server, signs in with
//! the password or the OAuth token it holds, and hands over the stream that is logged in. An extension that reads mail
//! speaks IMAP on that stream and never sees the credentials; one that sends mail speaks SMTP after the sign-in. The
//! connection code is the mail client's own ([`Client::connect`] and [`Smtp::connect`], with their TLS rules and the
//! one retry with a fresh OAuth token); nothing here reads a password except through the same [`AuthFactory`] the mail
//! sync uses. A plain TLS stream for a host of the manifest reuses the same TLS setup and signs in nowhere.

use crate::config::MailSecurity;
use crate::connect::stream::{Duplex, Kind, Stream, StreamLogin};
use crate::mail::imap_client::{platform_tls_config, tcp_connect, test_tls_config, tls_stream, Client, ConnectSettings, ImapError, Io, Limits};
use crate::mail::imap_sync::{connect_with_retry, AuthFactory};
use crate::mail::smtp_client::Smtp;
use std::io::{self, Read, Write};
use std::sync::Arc;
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
    /// Tests only: trust the pretend server's certificate in addition.
    test_root: Option<rustls::pki_types::CertificateDer<'static>>,
}

impl ImapLogin {
    /// Tests: any sign-in, and the certificate of the pretend server.
    pub fn with(security: MailSecurity, auth: Factory, test_root: rustls::pki_types::CertificateDer<'static>) -> ImapLogin {
        ImapLogin { security, limits: Limits::default(), auth, test_root: Some(test_root) }
    }
}

impl StreamLogin for ImapLogin {
    fn offers(&self, kind: Kind) -> bool {
        kind == Kind::Imap
    }

    fn open(&self, kind: Kind, host: &str, port: u16) -> Result<Stream, String> {
        if kind != Kind::Imap {
            return Err("this sign-in is for IMAP".into());
        }
        let settings = ConnectSettings { host: host.to_string(), port, security: self.security, limits: self.limits.clone() };
        let factory = (self.auth)(host, port)?;
        let client = connect_with_retry(factory.as_ref(), |a| match &self.test_root {
            Some(root) => Client::connect_test(&settings, root.clone(), a),
            None => Client::connect(&settings, a),
        })
        .map_err(|e| e.to_string())?;
        Ok(Box::new(Wired(client.into_stream().map_err(|e| e.to_string())?)))
    }
}

/// The SMTP sign-in: TLS or `STARTTLS` as the account says, `EHLO`, `AUTH`, with the mail sender's one retry on a refused
/// token; the stream comes back after the sign-in.
pub struct SmtpLogin {
    security: MailSecurity,
    limits: Limits,
    auth: Factory,
    /// Tests only: trust the pretend server's certificate in addition.
    test_root: Option<rustls::pki_types::CertificateDer<'static>>,
}

impl SmtpLogin {
    /// Tests: any sign-in, and the certificate of the pretend server.
    pub fn with(security: MailSecurity, auth: Factory, test_root: rustls::pki_types::CertificateDer<'static>) -> SmtpLogin {
        SmtpLogin { security, limits: Limits::default(), auth, test_root: Some(test_root) }
    }
}

impl StreamLogin for SmtpLogin {
    fn offers(&self, kind: Kind) -> bool {
        kind == Kind::Smtp
    }

    fn open(&self, kind: Kind, host: &str, port: u16) -> Result<Stream, String> {
        if kind != Kind::Smtp {
            return Err("this sign-in is for SMTP".into());
        }
        let settings = ConnectSettings { host: host.to_string(), port, security: self.security, limits: self.limits.clone() };
        let factory = (self.auth)(host, port)?;
        let smtp = crate::mail::send::connect_with_retry(factory.as_ref(), |a| match &self.test_root {
            Some(root) => Smtp::connect_test(&settings, root.clone(), a),
            None => Smtp::connect(&settings, a),
        })
        .map_err(|e| e.to_string())?;
        Ok(Box::new(Wired(smtp.into_stream().map_err(|e| e.to_string())?)))
    }
}

/// TLS from the first byte and no sign-in, with the mail client's TLS rules (the system's certificate check).
pub struct TlsLogin {
    limits: Limits,
    /// Tests only: trust the pretend server's certificate in addition.
    test_root: Option<rustls::pki_types::CertificateDer<'static>>,
}

impl TlsLogin {
    /// Tests: the certificate of the pretend server.
    pub fn with(test_root: rustls::pki_types::CertificateDer<'static>) -> TlsLogin {
        TlsLogin { limits: Limits::default(), test_root: Some(test_root) }
    }
}

/// Runs the TLS handshake now, so that a certificate that is not trusted fails the connect and not the first read.
fn handshake(io: &mut Io) -> Result<(), ImapError> {
    if let Io::Tls(tls) = io {
        let tls = &mut **tls;
        while tls.conn.is_handshaking() {
            tls.conn.complete_io(&mut tls.sock).map_err(crate::mail::imap_client::io_error)?;
        }
    }
    Ok(())
}

impl StreamLogin for TlsLogin {
    fn offers(&self, kind: Kind) -> bool {
        kind == Kind::Tls
    }

    fn open(&self, kind: Kind, host: &str, port: u16) -> Result<Stream, String> {
        if kind != Kind::Tls {
            return Err("this connection is for plain TLS".into());
        }
        let settings = ConnectSettings { host: host.to_string(), port, security: MailSecurity::ImplicitTls, limits: self.limits.clone() };
        let config = match &self.test_root {
            Some(root) => test_tls_config(root.clone()),
            None => platform_tls_config().map_err(|e| e.to_string())?,
        };
        let tcp = tcp_connect(&settings).map_err(|e| e.to_string())?;
        let mut io = tls_stream(config, host, tcp).map_err(|e| e.to_string())?;
        handshake(&mut io).map_err(|e| e.to_string())?;
        Ok(Box::new(Wired(io)))
    }
}
