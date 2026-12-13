//! Flow spans in the log of a `--dev` run (DEV-152): a subscriber for the `tracing` spans named `flow.<flow>.<step>` (DEV-026),
//! written by hand on the `tracing` core, with no `tracing-subscriber`. It keeps the name of a span and whether it was entered or
//! left, and nothing else: the fields of a span, events and spans of any other name are not even looked at.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tracing::span::{Attributes, Id, Record};
use tracing::{Metadata, Subscriber};

/// The most entered/left marks that wait for the window to take them.
const QUEUE_MAX: usize = 10_000;

/// What the subscriber saw, until the window moves it into the log: (span name, `enter` or `exit`).
#[derive(Default)]
pub struct Queue(Mutex<Vec<(&'static str, &'static str)>>);

impl Queue {
    fn push(&self, name: &'static str, phase: &'static str) {
        let mut q = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if q.len() < QUEUE_MAX {
            q.push((name, phase));
        }
    }

    /// Everything seen since the last call, in order.
    pub fn drain(&self) -> Vec<(&'static str, &'static str)> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Is this the name of a flow span?
fn is_flow(m: &Metadata<'_>) -> bool {
    m.is_span() && m.name().starts_with("flow.")
}

/// The subscriber: each span of a flow gets an id, and its entering and leaving go to the [`Queue`].
pub struct FlowSpans {
    next: AtomicU64,
    /// span id → (name, how many handles are alive)
    open: Mutex<HashMap<u64, (&'static str, usize)>>,
    queue: Arc<Queue>,
}

impl FlowSpans {
    pub fn new() -> (FlowSpans, Arc<Queue>) {
        let queue = Arc::new(Queue::default());
        (FlowSpans { next: AtomicU64::new(1), open: Mutex::new(HashMap::new()), queue: queue.clone() }, queue)
    }

    fn name_of(&self, id: &Id) -> Option<&'static str> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).get(&id.into_u64()).map(|(n, _)| *n)
    }
}

/// Install the subscriber for the whole process, for a `--dev` run. `None` when another subscriber is there already.
pub fn install() -> Option<Arc<Queue>> {
    let (subscriber, queue) = FlowSpans::new();
    tracing::subscriber::set_global_default(subscriber).ok().map(|()| queue)
}

impl Subscriber for FlowSpans {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        is_flow(metadata)
    }

    fn new_span(&self, attrs: &Attributes<'_>) -> Id {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.open.lock().unwrap_or_else(PoisonError::into_inner).insert(id, (attrs.metadata().name(), 1));
        Id::from_u64(id)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, _: &tracing::Event<'_>) {}

    fn enter(&self, id: &Id) {
        if let Some(name) = self.name_of(id) {
            self.queue.push(name, "enter");
        }
    }

    fn exit(&self, id: &Id) {
        if let Some(name) = self.name_of(id) {
            self.queue.push(name, "exit");
        }
    }

    fn clone_span(&self, id: &Id) -> Id {
        if let Some(entry) = self.open.lock().unwrap_or_else(PoisonError::into_inner).get_mut(&id.into_u64()) {
            entry.1 += 1;
        }
        id.clone()
    }

    fn try_close(&self, id: Id) -> bool {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(entry) = open.get_mut(&id.into_u64()) else { return false };
        entry.1 -= 1;
        if entry.1 == 0 {
            open.remove(&id.into_u64());
            true
        } else {
            false
        }
    }
}
