//! The binding of an add-on's services to a vault, and the runs and retentions that belong to one (EXT-410, #1505).
//!
//! A request of an add-on does not say which vault it is for, and the services are bound to another vault as soon as one is opened, also
//! while a run or a retention waits for a server. So the host numbers every binding ([`Binding`], a number that was never used before) and
//! remembers for each account the number its run or retention was started with ([`Works`]). The services of a binding ask
//! [`Works::admits`] first, for each request, and answer only when the binding is still the bound one and the work of the account was
//! started with it: the check and the choice of the vault are one look, because the check is made by the services that hold the vault.

use super::ledger::Ledger;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// The answer to a request of a run or a retention that was started for a vault that is not the bound one any more.
pub const STALE_RUN: &str = "this run was started for a vault that is not open any more (another vault was opened, or the vault or its addons folder changed): nothing was read or written, the next run in that vault goes on";

/// The answer to a request that reached services whose binding was closed (it was on its way at the switch).
pub const STALE_REQUEST: &str = "the vault of this request was closed or another one was opened: nothing was changed";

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

/// The runs and retentions that are going, by account, and the numbers of the bindings (EXT-410).
#[derive(Default)]
pub struct Works {
    /// The last number given; the first binding gets 1, so 0 is never a number of a binding.
    next: AtomicU64,
    going: Mutex<HashMap<String, Work>>,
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
        lock(&self.going).insert(account.to_string(), Work { binding: binding.number(), ledger });
    }

    /// The run or the retention of `account` has ended: what it was started with, none when there was no work.
    pub fn end(&self, account: &str) -> Option<Work> {
        lock(&self.going).remove(account)
    }

    /// The accounts whose work was started with another binding than `now` (none is bound: every account that has a work).
    pub fn left(&self, now: Option<u64>) -> Vec<String> {
        lock(&self.going).iter().filter(|(_, work)| Some(work.binding) != now).map(|(account, _)| account.clone()).collect()
    }

    /// Whether a request of the services of `binding` is answered. `account` is the account the request names, none for one that names none.
    /// A closed binding refuses with [`STALE_REQUEST`]. An account that has a work needs the number of `binding`, else [`STALE_RUN`]. An account that
    /// has no work (an action of a person), or none named, is answered unless some work of another binding is still going: the host cannot tell whose
    /// request it is then, so it is refused with [`STALE_RUN`].
    pub fn admits(&self, account: Option<&str>, binding: &Binding) -> Result<(), RpcError> {
        let now = binding.number();
        if now == 0 {
            return Err(refused(STALE_REQUEST));
        }
        let going = lock(&self.going);
        match account.and_then(|a| going.get(a)) {
            Some(work) if work.binding == now => Ok(()),
            Some(_) => Err(refused(STALE_RUN)),
            None if going.values().any(|work| work.binding != now) => Err(refused(STALE_RUN)),
            None => Ok(()),
        }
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
}
