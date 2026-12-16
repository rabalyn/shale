//! The clicks that may make a note (EXT-324): an add-on whose notes come only from a click of the person (Follow of the forge add-on, FRG-203) gets a new note
//! only in the vault the click was made in. The proposal of the add-on does not say which vault it was asked for, and the vault may have been changed while the
//! answer of a server was awaited, so the **host** remembers each click with its vault until the request ends, and looks at it when the proposal arrives.
//! An update (`update_only`, EXT-312) makes no note and needs no click.

use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INVALID_PARAMS};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

struct Click {
    no: u64,
    account: String,
    repo: String,
    number: String,
    /// The folder of the vault that was open at the click.
    root: PathBuf,
    /// The proposal came while another vault was open: nothing was written.
    turned_away: bool,
}

impl Click {
    /// Whether the note `id` (`owner/name#7`, `owner/name!7`) is the one this click asked for.
    fn names(&self, id: &str) -> bool {
        id.strip_prefix(self.repo.as_str()).and_then(|rest| rest.strip_prefix(['#', '!'])).is_some_and(|number| number == self.number)
    }
}

/// The clicks whose request is on its way.
#[derive(Default)]
pub struct Clicks {
    state: Mutex<(u64, Vec<Click>)>,
}

/// One click on its way: it is forgotten when this is dropped (the request was answered, failed, or nobody waits for it any more), and a proposal that
/// comes later than that is refused.
pub struct Ticket {
    clicks: Arc<Clicks>,
    no: u64,
}

impl Clicks {
    fn lock(&self) -> MutexGuard<'_, (u64, Vec<Click>)> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Remembers a click on item `number` of `repo` of `account` in the vault at `root`. Call it before the request is sent.
    pub fn begin(self: &Arc<Self>, account: &str, repo: &str, number: &str, root: &Path) -> Ticket {
        let mut state = self.lock();
        state.0 += 1;
        let no = state.0;
        state.1.push(Click { no, account: account.into(), repo: repo.into(), number: number.into(), root: root.to_path_buf(), turned_away: false });
        Ticket { clicks: Arc::clone(self), no }
    }

    /// Whether the proposal `params` may go into the vault at `root`: an update always; a new note when the click that asked for it was made in this vault. The click is the one
    /// on the item the proposal names; when there is none (the repository has another name by now) every click of the account that is on its way counts, and one of another vault is
    /// enough to refuse: a note that is not made can be asked for again, one in the wrong vault is there.
    pub fn check(&self, root: &Path, params: &Value) -> Result<(), RpcError> {
        if params.pointer("/layout/update_only").and_then(Value::as_bool) == Some(true) {
            return Ok(());
        }
        let text = |key: &str| params.get(key).and_then(Value::as_str).unwrap_or_default();
        let (account, id) = (text("account"), text("id"));
        let mut state = self.lock();
        let exact = state.1.iter().any(|c| c.account == account && c.names(id));
        let mut asked = false;
        let mut elsewhere = false;
        for c in state.1.iter_mut().filter(|c| c.account == account && (!exact || c.names(id))) {
            asked = true;
            if c.root != root {
                c.turned_away = true;
                elsewhere = true;
            }
        }
        match (asked, elsewhere) {
            (true, false) => Ok(()),
            (true, true) => Err(RpcError::new(INVALID_PARAMS, "another vault was opened before the note was ready: it was not made")),
            (false, _) => Err(RpcError::new(INVALID_PARAMS, "nobody asked for this note (any more): a new note is made only after a click")),
        }
    }
}

impl Ticket {
    /// The note of this click was refused, because another vault was open when it was ready.
    pub fn turned_away(&self) -> bool {
        self.clicks.lock().1.iter().any(|c| c.no == self.no && c.turned_away)
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.clicks.lock().1.retain(|c| c.no != self.no);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn new_note(account: &str, id: &str) -> Value {
        json!({"account": account, "id": id, "layout": {"title": "T"}})
    }

    // spec: EXT-324
    #[test]
    fn ext_324_a_new_note_goes_only_into_the_vault_of_its_click_and_an_update_needs_none() {
        let (a, b) = (Path::new("vault-a"), Path::new("vault-b"));
        let clicks = Arc::new(Clicks::default());
        assert!(clicks.check(a, &new_note("a1", "o/n#7")).is_err(), "nobody clicked");
        assert!(clicks.check(b, &json!({"account": "a1", "id": "o/n#7", "layout": {"update_only": true}})).is_ok(), "an update makes no note (EXT-312)");
        let seven = clicks.begin("a1", "o/n", "7", a);
        assert!(clicks.check(a, &new_note("a1", "o/n#7")).is_ok() && clicks.check(a, &new_note("a1", "o/n!7")).is_ok());
        assert!(!seven.turned_away());
        assert!(clicks.check(b, &new_note("a1", "o/n#7")).is_err() && seven.turned_away(), "another vault is open: the click is told");
        assert!(clicks.check(a, &new_note("a2", "o/n#7")).is_err(), "the click was on an item of another account");
        // a click in the other vault counts for its own item, not for the first one
        let eight = clicks.begin("a1", "o/n", "8", b);
        assert!(clicks.check(b, &new_note("a1", "o/n#8")).is_ok() && !eight.turned_away());
        assert!(clicks.check(b, &new_note("a1", "o/n#7")).is_err());
        assert!(clicks.check(b, &new_note("a1", "o/n#78")).is_err(), "`o/n#78` is neither of them, and one of the two clicks is of another vault");
        // the request ended: a proposal that comes later is refused
        drop(seven);
        assert!(clicks.check(a, &new_note("a1", "o/n#7")).is_err());
        // a repository that was renamed on the forge: the only click on its way is the one that asked
        assert!(clicks.check(b, &new_note("a1", "o/renamed#8")).is_ok());
    }
}
