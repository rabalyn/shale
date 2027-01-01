//! The pass for one writing request of an add-on that only reads (EXT-594): the host makes it for one change, the broker uses it up before the first byte of
//! the one request that matches a form, and the host closes it when the change ends. It knows whether it was used.

use std::sync::atomic::{AtomicU8, Ordering};

/// The segment of a form's path that stands for one whole number.
const ID_SEGMENT: &str = "{id}";

const OPEN: u8 = 0;
const USED: u8 = 1;
const CLOSED: u8 = 2;

/// A form of request that may write: the method, and the path below the account's address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteForm {
    pub method: String,
    pub path: String,
}

/// Lets one request through, once.
#[derive(Debug)]
pub struct WritePass {
    forms: Vec<WriteForm>,
    state: AtomicU8,
}

impl WritePass {
    pub fn new(forms: Vec<WriteForm>) -> WritePass {
        WritePass { forms, state: AtomicU8::new(OPEN) }
    }

    /// Whether `method` and the address `url` are of a form, for an account whose address has the path `base`. The address is compared as it is written: a query,
    /// percent-encoding, `..`, a doubled or trailing slash match nothing.
    pub fn covers(&self, method: &str, url: &str, base: &str) -> bool {
        let Some(path) = super::http::path_below(url, base) else { return false };
        self.forms.iter().any(|f| f.method == method && fits(&f.path, path))
    }

    /// Uses the pass up. True for one caller only, and never after [`WritePass::close`].
    pub fn claim(&self) -> bool {
        self.state.compare_exchange(OPEN, USED, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }

    /// Ends the pass, so nothing can use it any more; true when a request had used it.
    pub fn close(&self) -> bool {
        self.state.compare_exchange(OPEN, CLOSED, Ordering::SeqCst, Ordering::SeqCst) == Err(USED)
    }
}

/// Whether `path` is the form's path: the same segments, and a whole number where the form has `{id}`.
fn fits(form: &str, path: &str) -> bool {
    form.split('/').count() == path.split('/').count() && form.split('/').zip(path.split('/')).all(|(f, p)| if f == ID_SEGMENT { is_number(p) } else { f == p })
}

/// A whole number as a server writes it: digits without a sign or a leading zero, and no more than a `u64` holds.
fn is_number(segment: &str) -> bool {
    segment.bytes().all(|b| b.is_ascii_digit()) && (segment == "0" || !segment.starts_with('0')) && segment.parse::<u64>().is_ok()
}
