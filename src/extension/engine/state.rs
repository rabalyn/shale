//! What the page of an add-on keeps of the check of its engine (EXT-221): the question `engine/check` runs once in the background when the page is first drawn and again
//! when the person asks, and the answer, the version and fonts or the reason the engine is disabled, stays for the page to draw.

use crate::busy::Job;
use crate::extension::engine::run::EngineError;
use shale_source_protocol::EngineChecked;
use std::collections::BTreeMap;
use std::sync::mpsc::TryRecvError;

/// One engine's check.
pub enum Check {
    Running(Job<Result<EngineChecked, EngineError>>),
    /// The answer, or why the engine is disabled in words (EXT-030).
    Done(Result<EngineChecked, String>),
}

/// The checks of the engines by key (`<addon-id>/<id>`).
#[derive(Default)]
pub struct Checks(BTreeMap<String, Check>);

impl Checks {
    /// The check of `key`, a running one taken in when it has ended.
    pub fn poll(&mut self, key: &str) -> Option<&Check> {
        let ended = match self.0.get(key) {
            Some(Check::Running(job)) => match job.try_recv() {
                Ok(Ok(answer)) => Some(answer.map_err(|e| e.to_string())),
                Ok(Err(panic)) => Some(Err(panic)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("the check ended without an answer".to_string())),
            },
            _ => None,
        };
        if let Some(done) = ended {
            self.0.insert(key.to_string(), Check::Done(done));
        }
        self.0.get(key)
    }

    /// `key` is being checked by `job`.
    pub fn running(&mut self, key: &str, job: Job<Result<EngineChecked, EngineError>>) {
        self.0.insert(key.to_string(), Check::Running(job));
    }

    /// `key` cannot be checked: `why`.
    pub fn failed(&mut self, key: &str, why: String) {
        self.0.insert(key.to_string(), Check::Done(Err(why)));
    }

    /// Forget the answer of `key`, so that the page asks again.
    pub fn forget(&mut self, key: &str) {
        self.0.remove(key);
    }
}
