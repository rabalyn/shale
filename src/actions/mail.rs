//! `mail fetch` (CLI-025): fetch new IMAP mail into the local mail store, as the mail view's Sync does
//! (MAIL-030 to MAIL-039). The store is per-user state, so the command takes `instance.lock` (CLI-014).
//! It never starts a sign-in (CLI-019): an account without a stored password or sign-in is exit 4.

use super::{Ctx, Failure, Outcome};
use crate::cli::exit::Exit;
use crate::cli::parse::Invocation;
use crate::mail::imap_sync::{self, ConnectorFactory, Progress, SyncOptions};
use crate::mail::store::MailStore;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

/// Where the mail of this device is kept and how an account connects (the real thing; a test hands over a pretend server).
pub struct MailWorld {
    pub root: PathBuf,
    pub factory: ConnectorFactory,
    /// the store that the window has open: a command in the window fetches into it and opens no second one (CLI-035)
    pub store: Option<Arc<MailStore>>,
}

impl MailWorld {
    pub fn real() -> MailWorld {
        MailWorld { root: crate::mail::store::default_root(), factory: imap_sync::real_factory(), store: None }
    }
}

/// Fetch new mail of every account of the settings, or of the one named (its id or its name).
/// Ends 4 when no account could sign in, 3 when some failed.
pub fn fetch(inv: &Invocation, ctx: &Ctx) -> Result<Outcome, Failure> {
    let all = &ctx.env.config.mail_accounts;
    let wanted: Vec<_> = match inv.arg(0) {
        Some(name) => all.iter().filter(|a| a.id == name || a.name == name).collect(),
        None => all.iter().collect(),
    };
    if wanted.is_empty() {
        let message = match inv.arg(0) {
            Some(name) => format!("there is no mail account {name:?}; the accounts are: {}", all.iter().map(|a| a.id.as_str()).collect::<Vec<_>>().join(", ")),
            None => "no mail account is set up (Settings → Add-ons → Mail)".to_string(),
        };
        return Err(Failure::failed(message));
    }
    let _lock = ctx.instance_lock("the mail store")?;
    let store = match &ctx.env.mail.store {
        Some(open) => open.clone(),
        None => Arc::new(MailStore::open(&ctx.env.mail.root).map_err(|e| Failure::failed(format!("could not open the mail store {}: {}", ctx.env.mail.root.display(), e.0)))?),
    };
    let (mut text, mut accounts, mut failed, mut added, mut signed_out) = (String::new(), Vec::new(), Vec::new(), 0, 0);
    for account in wanted {
        if ctx.cancel.is_cancelled() {
            return Err(Failure::new(Exit::Interrupted, "interrupted"));
        }
        let display = if account.name.is_empty() { account.host.clone() } else { account.name.clone() };
        // the password comes from the keyring: no password is no sign-in here (CLI-019)
        let connector = match (ctx.env.mail.factory)(account, None) {
            Ok(c) => c,
            Err(why) => {
                signed_out += 1;
                text.push_str(&format!("{display}: {why}\n"));
                failed.push(format!("{display}: {why}"));
                accounts.push(json!({ "account": account.id, "added": 0, "errors": [why] }));
                continue;
            }
        };
        (ctx.say)(&format!("fetching {display}"));
        let (tx, rx) = channel();
        let done = AtomicBool::new(false);
        let cancel = ctx.cancel.flag();
        let summary = std::thread::scope(|s| {
            let job = s.spawn(|| {
                // (a panic is an error in Shale: it ends the wait below, and it is a failure of this account, never "0 new messages", CRASH-012)
                let r = crate::jobs::catch_job(crate::job_failure::Job::MailSync, || imap_sync::sync_account(&store, &account.id, &display, connector.as_ref(), &SyncOptions::default(), &tx, &cancel));
                done.store(true, Ordering::SeqCst);
                r.unwrap_or_else(|why| imap_sync::SyncSummary { errors: vec![why], folders_failed: 1, ..Default::default() })
            });
            loop {
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(Progress::FolderStarted { folder }) => (ctx.say)(&format!("{display}: {folder}")),
                    Ok(Progress::FolderDone { folder, added }) if added > 0 => (ctx.say)(&format!("{display}: {folder}: {added} new")),
                    Ok(_) => {}
                    Err(RecvTimeoutError::Timeout) if !done.load(Ordering::SeqCst) => {}
                    Err(_) => break,
                }
            }
            job.join().unwrap_or_else(|_| imap_sync::SyncSummary { errors: vec!["the fetch stopped unexpectedly".to_string()], folders_failed: 1, ..Default::default() })
        });
        if summary.cancelled {
            return Err(Failure::new(Exit::Interrupted, "interrupted"));
        }
        added += summary.messages_added;
        text.push_str(&format!("{display}: {} new message(s) in {} folder(s)\n", summary.messages_added, summary.folders_synced));
        for e in &summary.errors {
            text.push_str(&format!("{display}: {e}\n"));
            failed.push(format!("{display}: {e}"));
        }
        accounts.push(json!({ "account": account.id, "added": summary.messages_added, "folders": summary.folders_synced, "foldersFailed": summary.folders_failed, "errors": summary.errors }));
    }
    if signed_out == accounts.len() {
        return Err(Failure::new(Exit::SignIn, format!("{} Sign in in Shale: Settings → Add-ons → Mail.", failed.join("; "))));
    }
    text.push_str(&format!("Fetched {added} new message(s)."));
    let exit = if failed.is_empty() { Exit::Done } else { Exit::Partly };
    Ok(Outcome { failed, exit: Some(exit), ..Outcome::new(text, json!({ "added": added, "accounts": accounts })) })
}

#[cfg(test)]
mod tests {
    use crate::actions::test_support::{cli, env};
    use crate::config::{MailAccount, MailSecurity};
    use crate::mail::imap_client::{Client, ConnectSettings, ImapError, PlainAuth};
    use crate::mail::imap_fake_tests::{message, server_cert, FakeServer};
    use crate::mail::imap_sync::{Connector, ConnectorFactory};
    use std::sync::Arc;

    struct Pretend {
        settings: ConnectSettings,
        user: String,
        password: String,
    }

    impl Connector for Pretend {
        fn connect(&self) -> Result<Client, ImapError> {
            let mut a = PlainAuth::new(&self.user, &self.password);
            Client::connect_test(&self.settings, server_cert(), &mut a)
        }
    }

    fn account(id: &str) -> MailAccount {
        MailAccount { id: id.into(), name: format!("Mail {id}"), host: "localhost".into(), user: "ada".into(), security: MailSecurity::ImplicitTls, ..Default::default() }
    }

    /// A factory that connects to the pretend server for the account `ok` and has no password for any other.
    fn factory(server: &FakeServer, ok: &'static str) -> ConnectorFactory {
        let settings = server.settings();
        let (user, password) = {
            let state = server.state();
            (state.user.clone(), state.password.clone())
        };
        Arc::new(
            move |a, _| if a.id == ok { Ok(Arc::new(Pretend { settings: settings.clone(), user: user.clone(), password: password.clone() }) as Arc<dyn Connector>) } else { Err("no password for this account in the keyring".to_string()) },
        )
    }

    fn world(d: &test_dir::TestDir, server: &FakeServer, ok: &'static str, accounts: &[&str]) -> crate::actions::Env {
        let mut e = env(d);
        e.config.mail_accounts = accounts.iter().map(|a| account(a)).collect();
        e.mail = crate::actions::mail::MailWorld { root: d.join("mail"), factory: factory(server, ok), store: None };
        e
    }

    fn server() -> FakeServer {
        let server = FakeServer::start(MailSecurity::ImplicitTls);
        {
            let mut s = server.state();
            s.add_folder("INBOX", &[]);
            for i in 1..=3 {
                s.add_message("INBOX", message(&format!("mail {i}"), "Bob <bob@x.de>", &format!("hello {i}")), 1_794_657_600 - i * 3600);
            }
        }
        server
    }

    // spec: CLI-025, MAIL-032, CLI-014
    #[test]
    fn cli_025_mail_fetch_stores_new_mail_under_instance_lock_and_fetches_only_what_is_new() {
        let d = test_dir::TestDir::new("cli-mail-fetch");
        let server = server();
        let (code, out, err) = cli(&["mail", "fetch", "--json"], world(&d, &server, "a1", &["a1"]));
        assert_eq!(code, 0, "{err}");
        let doc: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!((&doc["result"]["outcome"]["added"], &doc["result"]["outcome"]["accounts"][0]["account"]), (&3.into(), &"a1".into()));
        assert!(err.contains("fetching Mail a1") && err.contains("INBOX"), "{err}");
        let store = crate::mail::store::MailStore::open(&d.join("mail")).unwrap();
        assert_eq!(store.reader().unwrap().count_messages().unwrap(), 3);
        drop(store);
        // a later fetch brings only what is new
        server.state().add_message("INBOX", message("mail 4", "Bob <bob@x.de>", "hello 4"), 1_794_657_600);
        let (code, out, _) = cli(&["mail", "fetch", "a1"], world(&d, &server, "a1", &["a1"]));
        assert_eq!(code, 0);
        assert!(out.contains("Mail a1: 1 new message(s)") && out.ends_with("Fetched 1 new message(s).\n"), "{out}");
        // a running Shale holds instance.lock: busy
        let running = crate::instance::acquire(&d.join("data"), std::time::Duration::ZERO).unwrap().expect("free");
        let (code, out, err) = cli(&["mail", "fetch"], world(&d, &server, "a1", &["a1"]));
        assert_eq!((code, out.as_str()), (6, ""));
        assert!(err.contains("a Shale window is running"), "{err}");
        drop(running);
    }

    // spec: CLI-025, CLI-019, CLI-008
    #[test]
    fn cli_025_an_account_without_a_stored_sign_in_is_exit_4_and_never_a_sign_in_and_an_unknown_one_a_failure() {
        let d = test_dir::TestDir::new("cli-mail-fetch-signin");
        let server = server();
        // none of the accounts can sign in: exit 4
        let (code, out, err) = cli(&["mail", "fetch"], world(&d, &server, "none", &["a1", "a2"]));
        assert_eq!((code, out.as_str()), (4, ""));
        assert!(err.contains("no password") && err.contains("Settings"), "{err}");
        // one signs in and one does not: partly done
        let (code, out, err) = cli(&["mail", "fetch"], world(&d, &server, "a1", &["a1", "a2"]));
        assert_eq!(code, 3, "{err}");
        assert!(out.contains("Mail a1: 3 new message(s)") && out.contains("Mail a2: no password"), "{out}");
        // no account at all, and a name that is none
        let (code, _, err) = cli(&["mail", "fetch"], world(&d, &server, "a1", &[]));
        assert_eq!(code, 1);
        assert!(err.contains("no mail account is set up"), "{err}");
        let (code, _, err) = cli(&["mail", "fetch", "zz"], world(&d, &server, "a1", &["a1"]));
        assert_eq!(code, 1);
        assert!(err.contains("no mail account \"zz\"") && err.contains("a1"), "{err}");
    }
}
