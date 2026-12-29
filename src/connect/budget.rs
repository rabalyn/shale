//! The byte budget of one run of an extension (SEC-078, ADR-0065 section 5.5): what moves both ways on its streams and in
//! its `http/request` calls is counted together, and when the budget is used up a stream is closed and a request refused,
//! so a program that went wrong cannot move the whole disk through the host's connection.

use std::sync::atomic::{AtomicU64, Ordering};

/// The bytes one run of an extension may move, both ways, on streams and in HTTP requests together: 2 GiB.
pub use crate::netlimits::RUN_BUDGET;

/// A counter with a cap, shared by every stream and request of one run.
pub struct Budget {
    used: AtomicU64,
    cap: AtomicU64,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget::new(RUN_BUDGET)
    }
}

impl Budget {
    pub fn new(cap: u64) -> Budget {
        Budget { used: AtomicU64::new(0), cap: AtomicU64::new(cap) }
    }

    /// A smaller cap (tests: no test moves 2 GiB).
    #[cfg(test)]
    pub fn set_cap(&self, cap: u64) {
        self.cap.store(cap, Ordering::SeqCst);
    }

    /// Counts `bytes` as moved; the words of the limit when that passes the cap (the bytes stay counted).
    pub fn spend(&self, bytes: u64) -> Result<(), String> {
        let before = self.used.fetch_add(bytes, Ordering::SeqCst);
        if before.saturating_add(bytes) > self.cap.load(Ordering::SeqCst) {
            return Err(Self::reason());
        }
        Ok(())
    }

    /// Whether nothing more may be moved: a stream is not opened and a request not made.
    pub fn exhausted(&self) -> bool {
        self.used.load(Ordering::SeqCst) >= self.cap.load(Ordering::SeqCst)
    }

    /// The words of the limit, for `net/close`, an error and the connection log.
    pub fn reason() -> String {
        "byte budget: this run of the extension has moved all the bytes it may (2 GiB, both ways, streams and HTTP requests together)".to_string()
    }

    /// How many bytes were counted (tests).
    #[cfg(test)]
    pub fn used(&self) -> u64 {
        self.used.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SEC-078
    #[test]
    fn sec_078_the_budget_counts_both_ways_together_and_refuses_what_passes_the_cap() {
        let budget = Budget::new(10);
        assert!(budget.spend(6).is_ok() && !budget.exhausted());
        assert!(budget.spend(4).is_ok(), "exactly the cap is allowed");
        assert!(budget.exhausted());
        assert!(budget.spend(1).unwrap_err().contains("byte budget"));
        assert_eq!(budget.used(), 11);
        assert_eq!(Budget::default().cap.load(Ordering::SeqCst), 2 << 30);
        budget.set_cap(100);
        assert!(!budget.exhausted());
    }
}
