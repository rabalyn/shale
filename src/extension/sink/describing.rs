//! What the window keeps of the description lines of one sink (EXT-150): the lines drawn under its fields, and the one request that may be in
//! flight. The page tells it the typed settings every frame ([`Describing::see`]); a change of them gets a new sequence number, a request is made
//! only when none is in flight and the lines are not those of the newest settings ([`Describing::due`]), and an answer counts only when its
//! sequence number is still the newest: an older one is dropped and the next frame asks again. Nothing here waits on a clock.

use crate::busy;
use std::sync::mpsc::TryRecvError;

/// The request in flight: the sequence number of the settings it was made for.
struct Inflight {
    seq: u64,
    job: busy::Job<Result<Vec<String>, String>>,
}

/// The lines of one sink and the state of their request.
#[derive(Default)]
pub struct Describing {
    /// The sequence number of the newest typed settings: it rises when they change.
    seq: u64,
    /// What the typed settings were when [`Describing::see`] looked last.
    seen: Option<String>,
    /// The sequence number the lines are the answer for (or that was given up on): the request is not made twice for it.
    answered: Option<u64>,
    inflight: Option<Inflight>,
    /// The lines the page draws.
    pub lines: Vec<String>,
}

impl Describing {
    /// The typed settings (as text, with every secret only as stored or not) are these: a change is a newer sequence number.
    pub fn see(&mut self, typed: &str) {
        if self.seen.as_deref() != Some(typed) {
            self.seen = Some(typed.to_string());
            self.seq += 1;
        }
    }

    /// The sequence number to ask for, when no request is in flight and the lines are not the answer for the newest settings.
    pub fn due(&self) -> Option<u64> {
        (self.inflight.is_none() && self.answered != Some(self.seq)).then_some(self.seq)
    }

    /// The request for `seq` was started as `job`.
    pub fn begin(&mut self, seq: u64, job: busy::Job<Result<Vec<String>, String>>) {
        self.inflight = Some(Inflight { seq, job });
    }

    /// The request for `seq` could not be started: no lines, and no new try until the settings change.
    pub fn give_up(&mut self, seq: u64) {
        self.lines.clear();
        self.answered = Some(seq);
    }

    /// Takes the answer of the request in flight when there is one. An answer for settings that changed meanwhile is dropped; a failed or hung
    /// request leaves no lines. True while a request is still in flight.
    pub fn poll(&mut self) -> bool {
        let Some(flight) = self.inflight.take() else { return false };
        let answer = match flight.job.try_recv() {
            Ok(answer) => answer.and_then(|a| a),
            Err(TryRecvError::Empty) => {
                self.inflight = Some(flight);
                return true;
            }
            Err(TryRecvError::Disconnected) => Err("the request ended".to_string()),
        };
        if flight.seq == self.seq {
            self.lines = answer.unwrap_or_default();
            self.answered = Some(flight.seq);
        }
        false
    }

    /// The lines are the answer for the newest settings: they do not change until something is typed.
    #[cfg(test)]
    pub fn is_answered(&self) -> bool {
        self.inflight.is_none() && self.answered == Some(self.seq)
    }

    /// The vault is being left: the request in flight is asked to stop.
    pub fn stop(&self) {
        if let Some(flight) = &self.inflight {
            flight.job.cancel();
        }
    }
}
