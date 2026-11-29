//! The Matrix client as the window uses it (`chat::backend::RealBackend`, CHAT-150, CHAT-151): one
//! [`MatrixHandle`] for all accounts, whose events are sorted every frame into what the settings' sign-in hears
//! ([`AccountEvent`]) and what each account's chat view hears (the updates of its [`MatrixSource`]).
//!
//! One handle (one thread, one runtime) serves every account: the client's work is waiting for the network
//! (CHAT-003), the accounts share the keyring and the folder (`accounts.rs`), and a second thread per account would
//! only multiply what ADR-0045 keeps to one. The window never waits: `poll` and `command` only move values between
//! the channels.

use super::{AccountInfo, Command, Event, MatrixHandle, SignInStep};
use crate::chat::backend::{AccountCmd, AccountEvent, AccountRow, RealBackend, SignInStep as Step};
use crate::chat::{ChatAccountEntry, ChatCommand, ChatSource, ChatUpdate, Waker};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

/// What was sorted out of the events and is not collected yet.
#[derive(Default)]
struct Queues {
    accounts: VecDeque<AccountEvent>,
    /// by account id: only the accounts that have a source
    chats: HashMap<String, VecDeque<ChatUpdate>>,
}

struct Shared {
    /// behind a lock: the thread's receiver of events is not `Sync`, and the backend is shared with the sources
    handle: Mutex<MatrixHandle>,
    queues: Mutex<Queues>,
}

impl Shared {
    fn queues(&self) -> std::sync::MutexGuard<'_, Queues> {
        self.queues.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn send(&self, command: Command) {
        self.handle.lock().unwrap_or_else(|e| e.into_inner()).send(command);
    }

    /// Sort what the thread has told since the last call.
    fn pump(&self) {
        loop {
            // the lock is not held while an event is sorted
            let event = self.handle.lock().unwrap_or_else(|e| e.into_inner()).try_recv();
            match event {
                Some(event) => self.route(event),
                None => break,
            }
        }
    }

    fn route(&self, event: Event) {
        let mut queues = self.queues();
        match event {
            Event::Chat { account, update } => {
                if let Some(q) = queues.chats.get_mut(&account) {
                    q.push_back(*update);
                }
            }
            other => {
                if let Some(e) = account_event(other) {
                    queues.accounts.push_back(e);
                }
            }
        }
    }
}

pub struct Backend {
    shared: Arc<Shared>,
}

impl Backend {
    /// Start the Matrix thread. `wake` is called after each event, from that thread, so the window draws a frame.
    pub fn start(wake: Waker) -> Result<Arc<Backend>, String> {
        let handle = MatrixHandle::spawn(move || wake())?;
        Ok(Arc::new(Backend { shared: Arc::new(Shared { handle: Mutex::new(handle), queues: Mutex::new(Queues::default()) }) }))
    }
}

fn row(a: AccountInfo) -> AccountRow {
    AccountRow { id: a.id, user_id: a.user_id, device_id: a.device_id, homeserver: a.homeserver, oauth: a.oauth }
}

/// What the settings hear of an event of the thread (the chat's own updates go to the sources).
fn account_event(event: Event) -> Option<AccountEvent> {
    Some(match event {
        Event::SignInProgress { step } => AccountEvent::Progress(match step {
            SignInStep::Discovering => Step::Discovering,
            SignInStep::ClientRegistered { .. } => Step::ClientRegistered,
            SignInStep::WaitingForBrowser { url } => Step::WaitingForBrowser { url },
            SignInStep::Finishing => Step::Finishing,
        }),
        Event::SignedIn { account, restored } => AccountEvent::SignedIn { account: row(account), restored },
        Event::RestoreFailed { account, message } => AccountEvent::RestoreFailed { account: row(account), message },
        Event::Accounts(all) => AccountEvent::Accounts(all.into_iter().map(row).collect()),
        Event::SignedOut { account } => AccountEvent::SignedOut(row(account)),
        Event::Forgotten { account } => AccountEvent::Forgotten(row(account)),
        Event::SessionEnded { account, message } => AccountEvent::SessionEnded { account, message },
        Event::MediaCacheCleared { account, result } => AccountEvent::MediaCacheCleared { account, result },
        Event::Failed { command, message } => AccountEvent::Failed { command: command.to_string(), message },
        Event::ServerVersions { .. } | Event::WhoAmI { .. } | Event::Chat { .. } => return None,
    })
}

impl RealBackend for Backend {
    fn account(&self, cmd: AccountCmd) {
        self.shared.send(match cmd {
            AccountCmd::SignIn { target, legacy } => Command::SignIn { target, legacy },
            AccountCmd::CancelSignIn => Command::CancelSignIn,
            AccountCmd::Restore => Command::Restore,
            AccountCmd::SignOut { account } => Command::SignOut { account },
            AccountCmd::ForgetLocally { account } => Command::ForgetLocally { account },
            AccountCmd::ClearMediaCache { account } => Command::ClearMediaCache { account },
            AccountCmd::Policy(policy) => Command::SetPolicy(policy),
        });
    }

    fn poll_accounts(&self) -> Vec<AccountEvent> {
        self.shared.pump();
        self.shared.queues().accounts.drain(..).collect()
    }

    fn connect(&self, entry: &ChatAccountEntry) -> Box<dyn ChatSource> {
        self.shared.queues().chats.insert(entry.id.clone(), VecDeque::new());
        self.shared.send(Command::ChatStart { account: entry.id.clone() });
        Box::new(MatrixSource { account: entry.id.clone(), shared: self.shared.clone() })
    }
}

/// The source of one account (CHAT-150): the commands of the window go to the Matrix thread, the updates of that
/// account's chat come back through the queue the backend keeps for it. Dropping it stops the account's chat.
pub struct MatrixSource {
    account: String,
    shared: Arc<Shared>,
}

impl ChatSource for MatrixSource {
    fn command(&mut self, command: ChatCommand) {
        self.shared.send(Command::Chat { account: self.account.clone(), command });
    }

    fn poll(&mut self) -> Vec<ChatUpdate> {
        self.shared.pump();
        self.shared.queues().chats.get_mut(&self.account).map(|q| q.drain(..).collect()).unwrap_or_default()
    }
}

impl Drop for MatrixSource {
    fn drop(&mut self) {
        self.shared.queues().chats.remove(&self.account);
        self.shared.send(Command::ChatStop { account: self.account.clone() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::SyncState;
    use std::time::{Duration, Instant};

    fn info(n: &str) -> AccountInfo {
        AccountInfo { id: format!("id-{n}"), user_id: format!("@{n}:x.org"), device_id: "D".into(), homeserver: "https://x.org".into(), oauth: true }
    }

    // spec: CHAT-151, CHAT-156
    #[test]
    fn the_threads_events_become_the_settings_events_and_the_chats_stay_out_of_them() {
        let steps = [
            (Event::SignInProgress { step: SignInStep::Discovering }, AccountEvent::Progress(Step::Discovering)),
            (Event::SignInProgress { step: SignInStep::ClientRegistered { reused: true } }, AccountEvent::Progress(Step::ClientRegistered)),
            (Event::SignInProgress { step: SignInStep::WaitingForBrowser { url: "https://a.x/y?z=1".into() } }, AccountEvent::Progress(Step::WaitingForBrowser { url: "https://a.x/y?z=1".into() })),
            (Event::SignInProgress { step: SignInStep::Finishing }, AccountEvent::Progress(Step::Finishing)),
            (Event::SignedIn { account: info("a"), restored: true }, AccountEvent::SignedIn { account: row(info("a")), restored: true }),
            (Event::RestoreFailed { account: info("a"), message: "m".into() }, AccountEvent::RestoreFailed { account: row(info("a")), message: "m".into() }),
            (Event::Accounts(vec![info("a"), info("b")]), AccountEvent::Accounts(vec![row(info("a")), row(info("b"))])),
            (Event::SignedOut { account: info("a") }, AccountEvent::SignedOut(row(info("a")))),
            (Event::Forgotten { account: info("a") }, AccountEvent::Forgotten(row(info("a")))),
            (Event::SessionEnded { account: "id-a".into(), message: "m".into() }, AccountEvent::SessionEnded { account: "id-a".into(), message: "m".into() }),
            (Event::Failed { command: "sign in", message: "m".into() }, AccountEvent::Failed { command: "sign in".into(), message: "m".into() }),
        ];
        for (event, want) in steps {
            assert_eq!(account_event(event), Some(want));
        }
        assert_eq!(account_event(Event::ServerVersions { server: "x".into(), versions: vec![] }), None);
        assert_eq!(account_event(Event::WhoAmI { account: "a".into(), user_id: "u".into(), device_id: "d".into() }), None);
        assert_eq!(account_event(Event::Chat { account: "a".into(), update: Box::new(ChatUpdate::Error("e".into())) }), None);
        let r = row(info("a"));
        assert!(r.oauth && r.homeserver == "https://x.org");
    }

    // spec: CHAT-150, CHAT-156
    #[test]
    fn the_chats_updates_reach_the_source_of_their_account_only_and_the_commands_go_to_the_thread() {
        let dir = test_dir::TestDir::new("matrix-backend");
        let config = super::super::Config { root: dir.join("matrix"), signin_timeout: Duration::from_secs(5) };
        let handle = MatrixHandle::spawn_with(config, || {}).unwrap();
        let backend = Backend { shared: Arc::new(Shared { handle: Mutex::new(handle), queues: Mutex::new(Queues::default()) }) };
        let entry = |n: &str| ChatAccountEntry { id: format!("id-{n}"), user_id: format!("@{n}:x.org"), homeserver: "https://x.org".into(), display_name: n.into(), ..Default::default() };
        let mut a = backend.connect(&entry("a"));
        let mut b = backend.connect(&entry("b"));
        // the accounts are not on this computer: their chats say so (an Account update with the reason), each to its own
        let end = Instant::now() + Duration::from_secs(20);
        let (mut got_a, mut got_b) = (vec![], vec![]);
        while (got_a.is_empty() || got_b.is_empty()) && Instant::now() < end {
            got_a.extend(a.poll());
            got_b.extend(b.poll());
            std::thread::sleep(Duration::from_millis(10));
        }
        for (got, who) in [(&got_a, "id-a"), (&got_b, "id-b")] {
            assert!(matches!(got.first(), Some(ChatUpdate::Account(i)) if matches!(&i.sync, SyncState::Error(e) if e.contains("no Matrix account"))), "{who}: {got:?}");
        }
        // a command for a chat that is not running is answered with an error, to the account that asked
        a.command(ChatCommand::OpenRoom { room: "!r:x.org".into() });
        let end = Instant::now() + Duration::from_secs(20);
        let mut errors = vec![];
        while errors.is_empty() && Instant::now() < end {
            errors.extend(a.poll().into_iter().filter(|u| matches!(u, ChatUpdate::Error(_))));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(errors.len(), 1);
        assert!(b.poll().is_empty(), "the other account heard nothing");
        // a source that is gone takes its queue with it
        drop(a);
        assert!(!backend.shared.queues().chats.contains_key("id-a") && backend.shared.queues().chats.contains_key("id-b"));
        // the settings' commands go through the same thread: a list of no accounts
        backend.account(AccountCmd::Restore);
        let end = Instant::now() + Duration::from_secs(20);
        let mut events = vec![];
        while events.is_empty() && Instant::now() < end {
            events = backend.poll_accounts();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(events, [AccountEvent::Accounts(vec![])]);
    }
}
