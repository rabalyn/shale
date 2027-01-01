//! The passes of one add-on's writing requests (EXT-594): the forms its manifest names, and for each account at most one [`WritePermit`] while the host runs
//! one change. The connection service takes the pass of the request's account; without one nothing may write.

use crate::connect::write_pass::{WriteForm, WritePass};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// The forms and the passes that are out.
#[derive(Default)]
pub struct Writes {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    forms: Vec<WriteForm>,
    out: HashMap<String, Arc<WritePass>>,
}

/// Lets one request of one account write while it lives. Dropping it, however the change ended, ends the pass.
pub struct WritePermit {
    writes: Arc<Writes>,
    account: String,
    pass: Arc<WritePass>,
}

impl WritePermit {
    /// Ends the pass and says whether a request used it: from now on nothing can.
    pub fn end(self) -> bool {
        self.pass.close()
    }
}

impl Drop for WritePermit {
    fn drop(&mut self) {
        self.pass.close();
        let mut inner = self.writes.lock();
        if inner.out.get(&self.account).is_some_and(|p| Arc::ptr_eq(p, &self.pass)) {
            inner.out.remove(&self.account);
        }
    }
}

impl Writes {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The forms of the add-on's manifest; none means no permit at all.
    pub fn set_forms(&self, forms: Vec<WriteForm>) {
        self.lock().forms = forms;
    }

    /// A permit for one change of `account`; none without forms, or while another one of this account is out.
    pub fn permit(self: &Arc<Self>, account: &str) -> Option<WritePermit> {
        let mut inner = self.lock();
        if inner.forms.is_empty() || inner.out.contains_key(account) {
            return None;
        }
        let pass = Arc::new(WritePass::new(inner.forms.clone()));
        inner.out.insert(account.to_string(), pass.clone());
        Some(WritePermit { writes: self.clone(), account: account.to_string(), pass })
    }

    /// The pass that is out for `account`.
    pub fn pass(&self, account: &str) -> Option<Arc<WritePass>> {
        self.lock().out.get(account).cloned()
    }

    /// Ends every pass, for a helper that stopped; each still says whether it was used.
    pub fn close_all(&self) {
        for pass in self.lock().out.values() {
            pass.close();
        }
    }
}
