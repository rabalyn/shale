//! The limits of PDF rendering in one place (PDF-048, #1277): how many documents render at once, how much memory and time
//! one document may use. The in-process renderer (`pdf::view`) uses them today; the confined PDF helper of #1275 takes the
//! same constants, [`Limiter`] and [`DocBudget`] unchanged, so the numbers do not live in two places. The numbers were
//! decided by the orchestrator, the owner is to confirm them.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// At most this many PDF documents render at the same time; the others wait for a free slot.
pub const MAX_PARALLEL_DOCUMENTS: usize = 2;
/// The memory the pages kept of one document may use together: width × height × 4 bytes of RGBA, summed (256 MB).
pub const DOCUMENT_PIXEL_BYTES: u64 = 256 << 20;
/// The time one document may spend drawing pages, besides the time of every page (`limits::PDF_RENDER_BUDGET`). When it is
/// spent, no further page starts.
pub const DOCUMENT_TIME_BUDGET: Duration = Duration::from_secs(60);

/// A queued render is dropped when nobody has asked for its result for this long (the embed that wanted it was closed or
/// scrolled away; one that is shown asks every 100 ms while it waits).
pub const WANTED_WITHIN: Duration = Duration::from_secs(5);

/// The error of a render that was dropped because nobody wanted it any more when its turn came.
pub const DROPPED: &str = "the render was dropped: nobody asks for it any more";

/// Whether somebody still asks for the result of a render: whoever shows it calls [`touch`](Self::touch) each time it asks.
pub struct Wanted {
    within: Duration,
    asked: Mutex<Instant>,
}

impl Wanted {
    pub fn new(within: Duration) -> Wanted {
        Wanted { within, asked: Mutex::new(Instant::now()) }
    }

    /// Somebody asks now.
    pub fn touch(&self) {
        *self.asked.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    /// Was the result asked for within the time given at the start?
    pub fn is_wanted(&self) -> bool {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner).elapsed() < self.within
    }
}

/// Lets at most `max` holders of a [`Slot`] run at once. A slot is given back when it is dropped, also when the holder
/// panics or is dropped before it ran, so a failed render never keeps a slot.
pub struct Limiter {
    max: usize,
    running: Mutex<usize>,
    freed: Condvar,
    /// the most slots that were ever held at once (a gauge for the tests)
    peak: AtomicUsize,
}

/// A place in a [`Limiter`]; dropping it frees the place.
pub struct Slot<'a> {
    limiter: &'a Limiter,
    // Test accounting follows the thread that acquired the slot.
    #[cfg(test)]
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl Limiter {
    pub const fn new(max: usize) -> Limiter {
        Limiter { max, running: Mutex::new(0), freed: Condvar::new(), peak: AtomicUsize::new(0) }
    }

    /// Wait for a free place.
    pub fn acquire(&self) -> Slot<'_> {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        while *running >= self.max {
            running = self.freed.wait(running).unwrap_or_else(PoisonError::into_inner);
        }
        self.take(&mut running)
    }

    /// A free place, or `None` when all are taken.
    #[cfg(test)]
    pub fn try_acquire(&self) -> Option<Slot<'_>> {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        (*running < self.max).then(|| self.take(&mut running))
    }

    fn take(&self, running: &mut usize) -> Slot<'_> {
        *running += 1;
        self.peak.fetch_max(*running, Ordering::Relaxed);
        #[cfg(test)]
        HELD_HERE.with(|h| h.set(h.get() + 1));
        Slot {
            limiter: self,
            #[cfg(test)]
            _thread: std::marker::PhantomData,
        }
    }

    /// How many places are held now.
    #[cfg(test)]
    pub fn running(&self) -> usize {
        *self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The most places that were held at once since the start.
    #[cfg(test)]
    pub fn peak(&self) -> usize {
        self.peak.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: the places this thread holds (a slot is a local of the render that took it, so it is given back on the same thread).
    static HELD_HERE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Tests: how many places of any limiter this thread holds now. Unlike [`Limiter::running`] of the process-wide
/// [`documents`] it is not changed by the renders of other tests that run beside it (DEV-130).
#[cfg(test)]
pub fn held_here() -> usize {
    HELD_HERE.with(std::cell::Cell::get)
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        #[cfg(test)]
        HELD_HERE.with(|h| h.set(h.get() - 1));
        *self.limiter.running.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        self.limiter.freed.notify_one();
    }
}

/// The limiter shared by every render of a PDF document in this process.
pub fn documents() -> &'static Limiter {
    static DOCUMENTS: Limiter = Limiter::new(MAX_PARALLEL_DOCUMENTS);
    &DOCUMENTS
}

/// Why the pages of a document after the last drawn one were not drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// the pages kept would use more than [`DOCUMENT_PIXEL_BYTES`]
    Pixels,
    /// the document spent its [`DOCUMENT_TIME_BUDGET`]
    Time,
}

/// What one document may still use: memory for its pages, time for the whole document and time for one page.
pub struct DocBudget {
    page: Duration,
    time: Duration,
    pixel_bytes: u64,
    started: Option<Instant>,
    /// the render is dropped at its turn when nobody asks for it any more
    wanted: Option<Arc<Wanted>>,
    /// the reason the last page was refused, if one was
    stopped: Option<Stop>,
}

impl DocBudget {
    pub fn new(page: Duration, time: Duration, pixel_bytes: u64) -> DocBudget {
        DocBudget { page, time, pixel_bytes, started: None, wanted: None, stopped: None }
    }

    /// The limits of showing a document: the page time of `limits`, [`DOCUMENT_TIME_BUDGET`], [`DOCUMENT_PIXEL_BYTES`].
    pub fn viewing() -> DocBudget {
        DocBudget::new(crate::limits::PDF_RENDER_BUDGET, DOCUMENT_TIME_BUDGET, DOCUMENT_PIXEL_BYTES)
    }

    /// The limits of an export: pages are drawn into the file one at a time and not kept, so memory is not counted.
    pub fn exporting() -> DocBudget {
        let time = DOCUMENT_TIME_BUDGET;
        #[cfg(test)]
        let time = EXPORT_TIME.get().unwrap_or(time);
        DocBudget::new(crate::limits::PDF_RENDER_BUDGET, time, u64::MAX)
    }

    /// The same budget with another time for one page.
    #[cfg(test)]
    pub fn with_page_time(mut self, page: Duration) -> DocBudget {
        self.page = page;
        self
    }

    /// The render is dropped at its turn (see [`start`](Self::start)) when `wanted` says nobody asks for it.
    pub fn with_wanted(mut self, wanted: Arc<Wanted>) -> DocBudget {
        self.wanted = Some(wanted);
        self
    }

    /// The document starts to render now, with its [`Slot`] held: its time counts from here, not from the wait. `false`
    /// when nobody wants the result any more (the embed went away while the render was queued): then nothing is drawn.
    pub fn start(&mut self) -> bool {
        self.started = Some(Instant::now());
        self.wanted.as_ref().is_none_or(|w| w.is_wanted())
    }

    /// The time the next page may take: that of a page, or what is left of the document's time when that is less.
    pub fn page_time(&self) -> Duration {
        self.page.min(self.time.saturating_sub(self.spent()))
    }

    fn spent(&self) -> Duration {
        self.started.map_or(Duration::ZERO, |s| s.elapsed())
    }

    /// May a page of `width` × `height` pixels be drawn? Yes (and its memory is counted) when the document has time left and
    /// the pixels of the pages so far and this one fit; else no, and [`stopped`](Self::stopped) says why.
    pub fn admit(&mut self, width: u64, height: u64) -> bool {
        if self.spent() >= self.time {
            self.stopped = Some(Stop::Time);
            return false;
        }
        let bytes = width.saturating_mul(height).saturating_mul(4);
        if bytes > self.pixel_bytes {
            self.stopped = Some(Stop::Pixels);
            return false;
        }
        self.pixel_bytes -= bytes;
        true
    }

    /// Why a page was refused, `None` when none was.
    pub fn stopped(&self) -> Option<Stop> {
        self.stopped
    }
}

#[cfg(test)]
thread_local! {
    /// A test sets the time of an export's document on its own thread (no clock to wait for).
    pub static EXPORT_TIME: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    // spec: PDF-048
    #[test]
    fn pdf_048_never_more_documents_render_at_once_than_the_limit() {
        let limiter = Arc::new(Limiter::new(MAX_PARALLEL_DOCUMENTS));
        let now = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let (limiter, now, seen) = (limiter.clone(), now.clone(), seen.clone());
                std::thread::spawn(move || {
                    let _slot = limiter.acquire();
                    seen.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    for _ in 0..50 {
                        std::thread::yield_now();
                    }
                    now.fetch_sub(1, Ordering::SeqCst);
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert!(seen.load(Ordering::SeqCst) <= MAX_PARALLEL_DOCUMENTS, "{} ran at once", seen.load(Ordering::SeqCst));
        assert!((1..=MAX_PARALLEL_DOCUMENTS).contains(&limiter.peak()), "{}", limiter.peak());
        assert_eq!(limiter.running(), 0);
        assert_eq!(MAX_PARALLEL_DOCUMENTS, 2);
    }

    // spec: PDF-048
    #[test]
    fn pdf_048_a_third_render_waits_until_one_of_the_two_is_done() {
        let limiter = Arc::new(Limiter::new(2));
        let (a, b) = (limiter.acquire(), limiter.acquire());
        assert!(limiter.try_acquire().is_none());
        let (tx, rx) = std::sync::mpsc::channel();
        let waiting = limiter.clone();
        let t = std::thread::spawn(move || {
            let _slot = waiting.acquire();
            tx.send(()).unwrap();
        });
        // both places are taken, so the third has not started
        assert!(rx.try_recv().is_err());
        drop(a);
        rx.recv().unwrap();
        t.join().unwrap();
        drop(b);
        assert_eq!(limiter.running(), 0);
    }

    // spec: PDF-048
    #[test]
    fn pdf_048_a_render_that_panics_or_is_dropped_before_it_ran_gives_its_slot_back() {
        static ONE: Limiter = Limiter::new(1);
        // a job of the app's own runner that panics while it holds the only slot
        let done = crate::jobs::spawn(
            || {
                let _slot = ONE.acquire();
                panic!("a malformed PDF")
            },
            || {},
        );
        assert!(done.recv().unwrap().is_err());
        assert_eq!(ONE.running(), 0);
        let slot = ONE.try_acquire().expect("the slot is free again");
        // a slot dropped without any work (an embed that went away) frees its place
        drop(slot);
        assert!(ONE.try_acquire().is_some());
    }

    // spec: PDF-048
    #[test]
    fn pdf_048_the_pixels_of_the_pages_kept_stay_within_the_budget() {
        // 100 × 100 pixels is 40 000 bytes: two fit in 80 000 + 1, the third does not
        let mut budget = DocBudget::new(Duration::from_secs(20), Duration::from_secs(60), 80_001);
        budget.start();
        assert!(budget.admit(100, 100));
        assert!(budget.admit(100, 100));
        assert!(!budget.admit(100, 100));
        assert_eq!(budget.stopped(), Some(Stop::Pixels));
        // a size that overflows the sum is refused, not wrapped
        assert!(!DocBudget::viewing().admit(u64::MAX, u64::MAX));
        assert_eq!(DOCUMENT_PIXEL_BYTES, 256 << 20);
    }

    // spec: PDF-048
    #[test]
    fn pdf_048_a_render_nobody_asks_for_any_more_is_dropped_at_its_turn() {
        let mut waiting = DocBudget::viewing().with_wanted(Arc::new(Wanted::new(Duration::ZERO)));
        assert!(!waiting.start(), "a window of zero is never fresh");
        let wanted = Arc::new(Wanted::new(Duration::from_secs(3600)));
        let mut shown = DocBudget::viewing().with_wanted(wanted.clone());
        wanted.touch();
        assert!(shown.start());
        assert!(DocBudget::viewing().start(), "a render with no handle is always wanted");
    }

    // spec: PDF-048
    #[test]
    fn pdf_048_a_document_with_no_time_left_starts_no_page() {
        let mut budget = DocBudget::new(Duration::from_secs(20), Duration::ZERO, DOCUMENT_PIXEL_BYTES);
        assert!(budget.start());
        assert_eq!(budget.page_time(), Duration::ZERO);
        assert!(!budget.admit(10, 10));
        assert_eq!(budget.stopped(), Some(Stop::Time));
        // with time left a page gets its own time, never more than the document has left
        let mut budget = DocBudget::viewing();
        budget.start();
        assert!(budget.page_time() <= crate::limits::PDF_RENDER_BUDGET);
        assert!(budget.admit(10, 10) && budget.stopped().is_none());
        assert_eq!(DOCUMENT_TIME_BUDGET, Duration::from_secs(60));
    }
}
