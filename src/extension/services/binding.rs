//! The binding of an add-on's services to a vault, and the runs and retentions that belong to one (EXT-410, #1505).
//!
//! A request of an add-on does not say which vault it is for, and the services are bound to another vault as soon as one is opened, also
//! while a run or a retention waits for a server. So the host numbers every binding ([`Binding`], a number that was never used before) and
//! remembers for each account the number its run or retention was started with ([`Works`]). The services of a binding ask
//! [`Works::admits`] first, for each request, and answer only when the binding is still the bound one and the work of the account was
//! started with it: the check and the choice of the vault are one look, because the check is made by the services that hold the vault.
//!
//! An action of the person (`invoke` and the other requests of the window) has no run: the add-on may wait for its server and ask for the vault
//! later (EXT-411, #1517). So the host also remembers every request it sends to the add-on ([`Asked`]) with the number of the binding it left under,
//! until the add-on has answered it or has stopped; while one of an earlier binding is open, the requests that could belong to it are refused.

use super::ledger::Ledger;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// The answer to a request of a run or a retention that was started for a vault that is not the bound one any more.
pub const STALE_RUN: &str = "this run was started for a vault that is not open any more (another vault was opened, or the vault or its addons folder changed): nothing was read or written, the next run in that vault goes on";

/// The answer to a request that reached services whose binding was closed (it was on its way at the switch).
pub const STALE_REQUEST: &str = "the vault of this request was closed or another one was opened: nothing was changed";

/// The answer to a request that may belong to an action that was started for a vault that is not the bound one any more and is still going on (EXT-411).
pub const STALE_ACTION: &str =
    "an action that was started for a vault that is not open any more is still going on (another vault was opened, or the vault or its addons folder changed): nothing was read or written, start the action again in the vault it is for";

/// The number of one binding of the services to a vault; 0 while it is closed (not the bound one).
#[derive(Default)]
pub struct Binding(AtomicU64);

impl Binding {
    /// The number the binding has now, 0 when it is closed.
    pub fn number(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    /// The services were bound to another vault, or to none: nothing that reaches them is answered any more.
    pub fn close(&self) {
        self.0.store(0, Ordering::SeqCst);
    }
}

/// What a run or a retention of one account was started with.
pub struct Work {
    /// The number of the binding it was started with.
    pub binding: u64,
    /// The ledger of the vault it was started for (a run; a retention has none): the end of the run is told to it, not to the ledger of the open vault.
    pub ledger: Option<Arc<Ledger>>,
}

/// A request that was sent to the add-on and is not answered yet (EXT-411).
struct Open {
    /// The account it names, none when it names none.
    account: Option<String>,
    /// The number of the binding it was sent under; 0 when no vault was bound (0 is never a bound number, so it is an earlier binding once a vault is open).
    binding: u64,
    /// It asks for or clears the caches of the add-on (`usage`, `usage/clear`): nobody's run and no action, so a run waits for its short answer (EXT-412).
    caches: bool,
}

/// What [`Works`] remembers, behind one lock, so a request is checked against runs, retentions and open requests in one look.
#[derive(Default)]
struct Table {
    going: HashMap<String, Work>,
    /// The open requests, by a number of their own: two requests of one account at a time are both remembered.
    open: HashMap<u64, Open>,
    /// The last number given to an open request.
    last_open: u64,
}

/// The runs and retentions that are going, by account, the requests that are open, and the numbers of the bindings (EXT-410, EXT-411).
#[derive(Default)]
pub struct Works {
    /// The last number given; the first binding gets 1, so 0 is never a number of a binding.
    next: AtomicU64,
    table: Mutex<Table>,
}

/// One request of the add-on that is open (EXT-411): it is remembered until this is dropped, which is when the add-on has answered it or has stopped.
pub struct Asked {
    works: Arc<Works>,
    key: u64,
}

impl Drop for Asked {
    fn drop(&mut self) {
        lock(&self.works.table).open.remove(&self.key);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn refused(why: &str) -> RpcError {
    RpcError::new(INTERNAL_ERROR, why)
}

impl Works {
    /// `binding` is the bound one from now on: it gets a number that was never used before, also when it is the same vault taken back.
    pub fn open(&self, binding: &Binding) {
        binding.0.store(self.next.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
    }

    /// A run or a retention of `account` begins with `binding` (from before its request leaves). A work of the account that was there is replaced.
    pub fn begin(&self, account: &str, binding: &Binding, ledger: Option<Arc<Ledger>>) {
        lock(&self.table).going.insert(account.to_string(), Work { binding: binding.number(), ledger });
    }

    /// The run or the retention of `account` has ended: what it was started with, none when there was no work.
    pub fn end(&self, account: &str) -> Option<Work> {
        lock(&self.table).going.remove(account)
    }

    /// The accounts whose work was started with another binding than `now` (none is bound: every account that has a work).
    pub fn left(&self, now: Option<u64>) -> Vec<String> {
        lock(&self.table).going.iter().filter(|(_, work)| Some(work.binding) != now).map(|(account, _)| account.clone()).collect()
    }

    /// A request is about to leave for the add-on (EXT-411): `account` is the account it names, `binding` the number of the bound binding (0 when none is
    /// bound). It is remembered until the returned [`Asked`] is dropped.
    pub fn ask(self: &Arc<Self>, account: Option<&str>, binding: u64) -> Asked {
        self.remember(Open { account: account.map(str::to_string), binding, caches: false })
    }

    /// Like [`Works::ask`], for a request about the caches of the add-on, which names no account ([`Works::caches_open`]).
    pub fn ask_caches(self: &Arc<Self>, binding: u64) -> Asked {
        self.remember(Open { account: None, binding, caches: true })
    }

    fn remember(self: &Arc<Self>, open: Open) -> Asked {
        let mut table = lock(&self.table);
        table.last_open += 1;
        let key = table.last_open;
        table.open.insert(key, open);
        Asked { works: Arc::clone(self), key }
    }

    /// Whether a request that was sent under another binding than `now` is still open (EXT-411, EXT-412); `now` none when no vault is bound, then every open
    /// request is of another binding. The request of an action of the person, a run or a retention counts alike: all of them are remembered until answered.
    pub fn other_open(&self, now: Option<u64>) -> bool {
        lock(&self.table).open.values().any(|o| Some(o.binding) != now)
    }

    /// Whether a request about the caches of the add-on is still open, whatever binding it was sent under (EXT-412).
    pub fn caches_open(&self) -> bool {
        lock(&self.table).open.values().any(|o| o.caches)
    }

    /// Whether a request of the services of `binding` is answered. `account` is the account the request names, none for one that names none.
    /// In this order: a closed binding refuses with [`STALE_REQUEST`]. A request that names an account is refused with [`STALE_RUN`] when the run or
    /// retention of the account is of another binding, and with [`STALE_ACTION`] when an open request that names the account, or one that names none,
    /// was sent under another binding; else it is answered when the account has a run, a retention or an open request that names it (of this binding).
    /// Any other request is answered unless some work of another binding ([`STALE_RUN`]) or some open request of another binding ([`STALE_ACTION`])
    /// is still going: the host cannot tell whose request it is then. An open request that names no account never admits, it can only refuse.
    pub fn admits(&self, account: Option<&str>, binding: &Binding) -> Result<(), RpcError> {
        let now = binding.number();
        if now == 0 {
            return Err(refused(STALE_REQUEST));
        }
        let table = lock(&self.table);
        if let Some(name) = account {
            if table.going.get(name).is_some_and(|work| work.binding != now) {
                return Err(refused(STALE_RUN));
            }
            if table.open.values().any(|o| o.binding != now && o.account.as_deref().is_none_or(|a| a == name)) {
                return Err(refused(STALE_ACTION));
            }
            if table.going.contains_key(name) || table.open.values().any(|o| o.account.as_deref() == Some(name)) {
                return Ok(());
            }
        }
        if table.going.values().any(|work| work.binding != now) {
            return Err(refused(STALE_RUN));
        }
        if table.open.values().any(|o| o.binding != now) {
            return Err(refused(STALE_ACTION));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-410
    #[test]
    fn ext_410_a_binding_gets_a_new_number_each_time_and_a_closed_one_has_none() {
        let works = Works::default();
        let binding = Binding::default();
        assert_eq!(binding.number(), 0, "not bound yet");
        works.open(&binding);
        let first = binding.number();
        assert_ne!(first, 0);
        binding.close();
        assert_eq!(binding.number(), 0);
        works.open(&binding);
        assert!(binding.number() > first, "the same binding taken back has a number that was never used");
    }

    // spec: EXT-410
    #[test]
    fn ext_410_a_request_is_admitted_by_the_number_of_its_account_s_work_and_by_any_work_of_an_earlier_binding() {
        let works = Works::default();
        let (a, b) = (Binding::default(), Binding::default());
        works.open(&a);
        works.begin("one", &a, None);
        assert!(works.admits(Some("one"), &a).is_ok() && works.admits(Some("other"), &a).is_ok() && works.admits(None, &a).is_ok());
        assert!(works.left(Some(a.number())).is_empty());
        // another binding is the bound one: the work of `one` is from an earlier one
        a.close();
        works.open(&b);
        assert_eq!(works.admits(Some("one"), &a).unwrap_err().message, STALE_REQUEST, "a closed binding");
        assert_eq!(works.admits(Some("one"), &b).unwrap_err().message, STALE_RUN, "its work belongs to the earlier binding");
        assert_eq!(works.admits(Some("other"), &b).unwrap_err().message, STALE_RUN, "no work of its own, but one of an earlier binding is still ending");
        assert_eq!(works.admits(None, &b).unwrap_err().message, STALE_RUN);
        works.begin("two", &b, None);
        assert!(works.admits(Some("two"), &b).is_ok(), "a work of the bound binding is answered");
        assert_eq!(works.left(Some(b.number())), ["one"]);
        assert_eq!(works.left(None).len(), 2, "no vault is bound: every work is an earlier one");
        // the work that ended frees the others
        assert!(works.end("one").is_some() && works.end("one").is_none());
        assert!(works.admits(Some("two"), &b).is_ok() && works.admits(None, &b).is_ok());
    }

    fn why(answer: Result<(), RpcError>) -> String {
        answer.unwrap_err().message
    }

    // spec: EXT-411
    #[test]
    fn ext_411_an_open_request_of_an_earlier_binding_refuses_what_could_be_its_own_and_only_what_could_be_its_own() {
        let works = Arc::new(Works::default());
        let (a, b) = (Binding::default(), Binding::default());
        works.open(&a);
        let earlier = a.number();
        let first = works.ask(Some("one"), earlier);
        assert!(works.admits(Some("one"), &a).is_ok() && works.admits(Some("other"), &a).is_ok() && works.admits(None, &a).is_ok(), "in its own binding nothing is refused");
        a.close();
        works.open(&b);
        assert_eq!(why(works.admits(Some("one"), &a)), STALE_REQUEST, "a closed binding comes first");
        assert_eq!(why(works.admits(Some("one"), &b)), STALE_ACTION, "the account of the open request");
        assert_eq!(why(works.admits(Some("other"), &b)), STALE_ACTION, "another account, but the host cannot tell whose request it is");
        assert_eq!(why(works.admits(None, &b)), STALE_ACTION, "a request that names no account");
        // an action of the new binding for another account is served: the earlier one does not name it
        let second = works.ask(Some("two"), b.number());
        assert!(works.admits(Some("two"), &b).is_ok(), "an open request of this binding that names the account admits it");
        assert_eq!(why(works.admits(Some("one"), &b)), STALE_ACTION);
        assert_eq!(why(works.admits(Some("other"), &b)), STALE_ACTION, "an account that nothing names is refused while an earlier request is open");
        assert_eq!(why(works.admits(None, &b)), STALE_ACTION);
        // an earlier request that names no account refuses every account
        let unnamed = works.ask(None, earlier);
        assert_eq!(why(works.admits(Some("two"), &b)), STALE_ACTION);
        drop(first);
        assert_eq!(why(works.admits(Some("two"), &b)), STALE_ACTION, "the unnamed one is still open");
        drop(unnamed);
        assert!(works.admits(Some("two"), &b).is_ok() && works.admits(Some("one"), &b).is_ok() && works.admits(None, &b).is_ok());
        drop(second);
        assert!(works.admits(None, &b).is_ok(), "the table is empty again");
    }

    // spec: EXT-412, EXT-411
    #[test]
    fn ext_412_the_question_whether_a_request_of_another_binding_is_open_ignores_the_requests_of_the_bound_one_and_work_that_is_no_request() {
        let works = Arc::new(Works::default());
        let (a, b) = (Binding::default(), Binding::default());
        works.open(&a);
        assert!(!works.other_open(Some(a.number())), "nothing is open");
        let mine = works.ask(Some("one"), a.number());
        works.begin("one", &a, None);
        assert!(!works.other_open(Some(a.number())), "a request of the bound binding makes nothing wait, and a run is no open request");
        // another binding is bound: the request of the earlier one is the reason
        a.close();
        works.open(&b);
        assert!(works.other_open(Some(b.number())));
        assert!(works.other_open(None), "no vault is bound: every open request is of another binding");
        let named_none = works.ask(None, b.number());
        drop(mine);
        assert!(!works.other_open(Some(b.number())), "the earlier request ended; the one of this binding that names no account is no reason");
        drop(named_none);
        // sent while no vault was bound: an earlier binding once a vault is open
        let early = works.ask(Some("one"), 0);
        assert!(works.other_open(Some(b.number())));
        drop(early);
        assert!(!works.other_open(Some(b.number())) && !works.other_open(None));
    }

    // spec: EXT-412
    #[test]
    fn ext_412_only_an_open_request_about_the_caches_is_one_and_it_is_forgotten_with_its_answer() {
        let works = Arc::new(Works::default());
        let binding = Binding::default();
        works.open(&binding);
        let action = works.ask(None, binding.number());
        assert!(!works.caches_open(), "an action that names no account is none");
        let caches = works.ask_caches(binding.number());
        assert!(works.caches_open() && !works.other_open(Some(binding.number())), "it is one of the bound binding");
        drop(caches);
        assert!(!works.caches_open());
        drop(action);
    }

    // spec: EXT-411
    #[test]
    fn ext_411_the_run_of_an_account_wins_over_its_open_request_and_a_work_of_an_earlier_binding_refuses_an_unnamed_request_of_this_one() {
        let works = Arc::new(Works::default());
        let (a, b) = (Binding::default(), Binding::default());
        works.open(&a);
        works.begin("one", &a, None);
        let sync = works.ask(Some("one"), a.number());
        a.close();
        works.open(&b);
        assert_eq!(why(works.admits(Some("one"), &b)), STALE_RUN, "both could apply: the text of the run wins");
        assert_eq!(why(works.admits(Some("two"), &b)), STALE_RUN);
        assert_eq!(why(works.admits(None, &b)), STALE_RUN);
        // a request of this binding that names no account does not admit an account while the work of the earlier binding goes on
        let unnamed = works.ask(None, b.number());
        assert_eq!(why(works.admits(Some("two"), &b)), STALE_RUN, "an open request that names no account can only refuse");
        // one that names the account does, as its action is of this binding
        let named = works.ask(Some("two"), b.number());
        assert!(works.admits(Some("two"), &b).is_ok());
        assert_eq!(why(works.admits(Some("one"), &b)), STALE_RUN);
        drop((unnamed, named));
        // the run has ended but the request of the window is still open: the run's account is refused with the text of the action
        assert!(works.end("one").is_some());
        assert_eq!(why(works.admits(Some("one"), &b)), STALE_ACTION);
        drop(sync);
        assert!(works.admits(Some("one"), &b).is_ok() && works.admits(None, &b).is_ok());
    }

    // spec: EXT-411
    #[test]
    fn ext_411_two_open_requests_of_one_account_are_both_remembered_and_one_that_was_begun_with_no_vault_bound_is_an_earlier_binding() {
        let works = Arc::new(Works::default());
        let (a, b) = (Binding::default(), Binding::default());
        works.open(&a);
        let (one, two) = (works.ask(Some("one"), a.number()), works.ask(Some("one"), a.number()));
        a.close();
        works.open(&b);
        assert_eq!(why(works.admits(Some("one"), &b)), STALE_ACTION);
        drop(one);
        assert_eq!(why(works.admits(Some("one"), &b)), STALE_ACTION, "the second request is still open");
        drop(two);
        assert!(works.admits(Some("one"), &b).is_ok());
        // no vault was bound when it was sent: 0 is no number of a binding
        let none = works.ask(Some("one"), 0);
        assert_eq!(why(works.admits(Some("one"), &b)), STALE_ACTION);
        assert_eq!(why(works.admits(None, &b)), STALE_ACTION);
        drop(none);
        assert!(works.admits(Some("one"), &b).is_ok());
        // a binding that is not bound refuses first, whatever is open
        let late = works.ask(Some("one"), 0);
        assert_eq!(why(works.admits(Some("one"), &Binding::default())), STALE_REQUEST);
        drop(late);
    }
}
