//! The IMAP sign-in of the host-opened streams (EXT-042): the host connects to the account's server, signs in with
//! the password or the OAuth token it holds, and hands over the stream that is logged in. An extension that reads mail
//! speaks IMAP on that stream and never sees the credentials. The connection code is the mail client's own
//! ([`Client::connect`], with its TLS rules and the one retry with a fresh OAuth token); nothing here reads a password
//! except through the same [`AuthFactory`] the mail sync uses.

use crate::config::MailSecurity;
use crate::connect::stream::{Kind, Stream, StreamLogin};
use crate::mail::imap_client::{Client, ConnectSettings, Limits};
use crate::mail::imap_sync::{connect_with_retry, AuthFactory};
use std::sync::Arc;

/// How the sign-in for a server at `host` and `port` is made.
pub type Factory = Arc<dyn Fn(&str, u16) -> Result<Arc<dyn AuthFactory>, String> + Send + Sync>;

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
    fn open(&self, kind: Kind, host: &str, port: u16) -> Result<Stream, String> {
        let Kind::Imap = kind;
        let settings = ConnectSettings { host: host.to_string(), port, security: self.security, limits: self.limits.clone() };
        let factory = (self.auth)(host, port)?;
        let client = connect_with_retry(factory.as_ref(), |a| match &self.test_root {
            Some(root) => Client::connect_test(&settings, root.clone(), a),
            None => Client::connect(&settings, a),
        })
        .map_err(|e| e.to_string())?;
        Ok(Box::new(client.into_stream().map_err(|e| e.to_string())?))
    }
}
