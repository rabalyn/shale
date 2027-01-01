//! The last step of the wizard (SYNC-057, SYNC-058): what the remote holds before the first sync,
//! and the result of the test sync in plain words.

use crate::git::Git;
use std::ffi::OsStr;
use std::path::Path;

/// What the server's repository holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remote {
    Empty,
    HasNotes,
}

/// Ask the server what is in `origin` (`git ls-remote`): also the first real test of the address and
/// the sign-in, before anything is merged. The error is git's own message.
pub fn inspect(git: &Git, vault: &Path) -> Result<Remote, String> {
    let o = crate::git::transfer::ls_remote(git, vault, None, &[OsStr::new("--heads")], &[])?;
    if !o.ok {
        return Err(if o.stderr.is_empty() { "git ls-remote failed".into() } else { o.stderr });
    }
    Ok(if o.text().is_empty() { Remote::Empty } else { Remote::HasNotes })
}

/// Does the vault hold any note or drawing (the first few thousand files are looked at)?
pub fn vault_has_notes(vault: &Path) -> bool {
    fn walk(dir: &Path, budget: &mut usize) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else { return false };
        for e in entries.flatten() {
            if *budget == 0 {
                return false;
            }
            *budget -= 1;
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                if walk(&e.path(), budget) {
                    return true;
                }
            } else if crate::git::history::tracked(Path::new(&name)) {
                return true;
            }
        }
        false
    }
    walk(vault, &mut 5000)
}

/// What the first sync will do, in words (SYNC-057).
pub fn what_happens(remote: Remote, vault_has_notes: bool) -> &'static str {
    match (remote, vault_has_notes) {
        (Remote::Empty, true) => "The repository on the server is empty, so your notes will be uploaded to it.",
        (Remote::Empty, false) => "The repository on the server is empty and so is this vault, so there is nothing to copy yet. Notes you write from now on are uploaded.",
        (Remote::HasNotes, false) => "The repository on the server already has notes. They will be downloaded into this vault.",
        (Remote::HasNotes, true) => {
            "Both this vault and the repository on the server have notes. Shale merges them: nothing is deleted, and when the same note differs in both places both versions are kept, one as a copy marked “conflict”."
        }
    }
}

/// What the move of a local history into the vault means for the first sync (SYNC-075).
pub fn history_moved() -> &'static str {
    "The versions Shale kept of your notes on this computer have moved into the vault, so they stay in the history panel. The first sync sends them to the server together with your notes."
}

/// What went wrong, told apart so the wizard and the sync can say what to do (SYNC-058, SYNC-077…).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Wrong or missing user name or token.
    Sign,
    /// Git asked for a login and there was none to hand over.
    NoLogin,
    /// The server refused a password and wants a token (two-factor login, no passwords for git).
    TokenNeeded,
    NoNetwork,
    NoRepository,
    /// The server does not know the SSH key.
    SshKey,
    /// The SSH key has a passphrase and the ssh-agent does not hold it.
    KeyLocked,
    /// The SSH key has a passphrase and no ssh-agent runs.
    NoAgent,
    HostKey,
    Certificate,
    /// A login page of a proxy answered instead of git.
    LoginPage,
    Other(String),
}

/// The cases whose words hold no text of git.
pub(super) const FIXED: [Problem; 11] =
    [Problem::Sign, Problem::NoLogin, Problem::TokenNeeded, Problem::NoNetwork, Problem::NoRepository, Problem::SshKey, Problem::KeyLocked, Problem::NoAgent, Problem::HostKey, Problem::Certificate, Problem::LoginPage];

/// The guide note with one section for each case (SYNC-082).
pub const GUIDE_NOTE: &str = "Git sync sign-in problems";

/// Read git's error text (the cases that need no more than that; `diagnose::diagnose` adds what
/// the cheap checks found).
pub fn classify(error: &str) -> Problem {
    let e = error.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| e.contains(w));
    // Shale's own sentence says why; git's words before it say no more than that nothing was handed over
    if has(&["shale could not hand over"]) {
        Problem::Other(error.trim().to_string())
    } else if has(&["permission denied (publickey", "no matching host key type", "sign_and_send_pubkey"]) {
        Problem::SshKey
    } else if has(&["host key verification failed", "remote host identification has changed"]) {
        Problem::HostKey
    // "certificate verification failed" is what a git with GnuTLS says (Debian, Ubuntu)
    } else if has(&["ssl certificate", "certificate verify failed", "certificate verification failed", "unable to get local issuer", "self-signed", "self signed", "ssl: no alternative certificate", "error setting certificate"])
        && !has(&["authentication failed"])
    {
        Problem::Certificate
    } else if has(&["text/html", "<html", "<!doctype html", "unable to update url base from redirection", "-http-push failed"]) {
        Problem::LoginPage
    } else if has(&["password authentication", "two-factor", "two factor", "2fa", "personal access token"]) && has(&["authentication failed", "access denied", "invalid username or password", "401", "403", "not supported", "removed"]) {
        Problem::TokenNeeded
    } else if has(&["could not read password", "could not read username", "unable to read askpass response", "terminal prompts disabled"])
        && !has(&["authentication failed", "invalid username or password", "invalid credentials", "http basic: access denied", "returned error: 401", "returned error: 403", "unauthorized"])
    {
        Problem::NoLogin
    } else if has(&["authentication failed", "invalid username or password", "invalid credentials", "http basic: access denied", "returned error: 401", "returned error: 403", "unauthorized"]) {
        Problem::Sign
    } else if has(&[
        "could not resolve host",
        "failed to connect",
        "connection refused",
        "network is unreachable",
        "timed out",
        "could not connect",
        "temporary failure in name resolution",
        "no route to host",
        "name or service not known",
        "connection reset",
        "could not resolve hostname",
        // through the connection broker (SEC-071) git's curl says the proxy could not make the connection
        "cannot complete socks5 connection",
    ]) {
        Problem::NoNetwork
    } else if has(&["repository not found", "not found", "does not appear to be a git repository", "returned error: 404", "does not exist"]) {
        Problem::NoRepository
    } else {
        Problem::Other(error.trim().to_string())
    }
}

impl Problem {
    /// What went wrong, in plain words.
    pub fn what(&self) -> String {
        match self {
            Problem::Sign => "The server did not accept the sign-in: the user name or the token is wrong, or the token has expired or may not use repositories.".into(),
            Problem::NoLogin => "Shale has no password it could hand over for this server.".into(),
            Problem::TokenNeeded => "The server refused a password: it wants a personal access token instead (the account may use two-factor login, or the server no longer takes passwords for git).".into(),
            Problem::NoNetwork => "Shale could not reach the server.".into(),
            Problem::NoRepository => "The server has no repository at this address, or your account may not use it.".into(),
            Problem::SshKey => "The server did not accept your SSH key.".into(),
            Problem::KeyLocked => "Your SSH key is protected by a passphrase, and your ssh-agent does not hold it, so it cannot be used.".into(),
            Problem::NoAgent => "Your SSH key is protected by a passphrase, and no ssh-agent is running to unlock it.".into(),
            Problem::HostKey => "Shale could not check the server's SSH key: it is new to this computer or not the one this computer remembers, so Shale stopped.".into(),
            Problem::Certificate => {
                let words = "The server's certificate could not be checked (it may be self-signed or expired). Shale does not go on without a valid certificate.";
                // a system without a certificate store that Shale knows says so (SEC-101): the same hint as a curl that fails the check
                match crate::sandbox::policies::etc::certificate_hint() {
                    Some(hint) => format!("{words} {hint}"),
                    None => words.into(),
                }
            }
            Problem::LoginPage => "A login page answered instead of git: a proxy or single sign-on in front of the server wants a sign-in first.".into(),
            Problem::Other(e) => format!("The sync did not work: {e}"),
        }
    }

    /// What to do about it, in one short sentence.
    pub fn fix(&self) -> Option<&'static str> {
        Some(match self {
            Problem::Sign | Problem::NoLogin => "Go back and enter the token again.",
            Problem::TokenNeeded => "Make a token on the server's website and enter it in the sign-in step instead of the password.",
            Problem::NoNetwork => "Check your internet connection and the address of the server, then try again.",
            Problem::NoRepository => "Go back and pick or create the repository.",
            Problem::SshKey => "Add the public key to your account on the server (the page is linked in the previous step), then try again.",
            Problem::KeyLocked => "Unlock it once with ssh-add in a terminal (Shale never asks for or keeps a passphrase), then try again.",
            Problem::NoAgent => "Start an ssh-agent and add the key with ssh-add (Shale never asks for or keeps a passphrase), then try again.",
            Problem::HostKey => "If you did not expect a change, do not go on; if the server is new or was set up again, turn on sync again to see its fingerprint and confirm it, or remove its old entry.",
            Problem::LoginPage => "Let the paths of git through the proxy (sign in with a token), or use an SSH key.",
            Problem::Certificate | Problem::Other(_) => return None,
        })
    }

    /// In plain words, with what to do.
    pub fn words(&self) -> String {
        match self.fix() {
            Some(fix) => format!("{} {fix}", self.what()),
            None => self.what(),
        }
    }

    /// The heading of [`GUIDE_NOTE`] that tells more, for the cases that have one (SYNC-082).
    pub fn guide(&self) -> Option<&'static str> {
        Some(match self {
            Problem::Sign => "The token was not accepted",
            Problem::NoLogin => "Shale has no password for the server",
            Problem::TokenNeeded => "The server wants a token, not a password",
            Problem::SshKey => "The server does not know your SSH key",
            Problem::KeyLocked => "The key is locked: add it to the ssh-agent",
            Problem::NoAgent => "No ssh-agent is running",
            Problem::HostKey => "The server's host key changed",
            Problem::LoginPage => "A login page is in front of the server",
            Problem::NoNetwork | Problem::NoRepository | Problem::Certificate | Problem::Other(_) => return None,
        })
    }

    /// The case whose words these are (the wizard hands words on as text): None for any other text.
    pub fn from_words(text: &str) -> Option<Problem> {
        FIXED.iter().find(|p| p.words() == text).cloned()
    }
}
