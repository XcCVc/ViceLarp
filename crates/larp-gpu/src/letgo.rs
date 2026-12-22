//! Host buffers let go where no frame waits for it.
//!
//! The last release of a buffer is the driver's destroy path: it unmaps it, frees its address and destroys the
//! allocation, under a lock of the driver's that every creation on any thread takes too. A capture of a heavy scene
//! (skuza-oss/vodka 6f7d9d7) has the landing thread in one such destroy for 64.8 ms while six recording threads wait
//! 36 ms each inside `CreateCommittedResource`: a frame of 79 ms with none of the layer's own locks held. The two
//! must not meet, and a heavy scene made them meet every frame: its lists need more scratch chunks than their pool
//! keeps, so the recording threads made the difference and the lander destroyed it again when the lists landed.
//!
//! - [`Surplus`]: what a pool turned away at its cap waits a while for the next taker, so the cycle ends after one
//!   frame. How much may wait follows the card's room ([`may_wait`]): none on a full card.
//! - [`later`]: what goes for good goes on a thread of its own, bounded, so nothing piles up behind a slow driver.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// Frames a buffer waits for a taker: long enough for the gaps between the heavy frames of one scene, short enough
/// that a scene that got lighter gives its memory back within a second or two.
pub(crate) const WAIT: u64 = 90;

/// The bytes that may wait, `most` at most: half the card's room under its target at the last look, and none where
/// the system reports no figures. Reads one atomic.
pub(crate) fn may_wait(most: u64) -> u64 {
    waits_with(crate::cardmem::room().1, most)
}

fn waits_with(room: Option<u64>, most: u64) -> u64 {
    room.map_or(0, |room| (room / 2).min(most))
}

/// Things a pool turned away, the oldest first: each with its bytes and the frame it came on.
pub(crate) struct Surplus<T> {
    waiting: Vec<(T, u64, u64)>,
    bytes: u64,
}

impl<T> Surplus<T> {
    pub(crate) const fn new() -> Self {
        Surplus { waiting: Vec::new(), bytes: 0 }
    }

    /// Keeps `thing` unless that takes what waits past `most`: then it comes back.
    pub(crate) fn give(&mut self, thing: T, size: u64, frame: u64, most: u64) -> Option<T> {
        if size > most.saturating_sub(self.bytes) {
            return Some(thing);
        }
        // Two givers may have read the frame in the other order: the list stays sorted by it.
        let frame = self.waiting.last().map_or(frame, |w| w.2.max(frame));
        self.bytes += size;
        self.waiting.push((thing, size, frame));
        None
    }

    /// The thing of `size` bytes that came last.
    pub(crate) fn take(&mut self, size: u64) -> Option<T> {
        let at = self.waiting.iter().rposition(|w| w.1 == size)?;
        self.bytes -= size;
        Some(self.waiting.remove(at).0)
    }

    /// What leaves on `frame`: what has waited [`WAIT`] frames, and the oldest past `most`, for the caller to let go
    /// with no lock held.
    pub(crate) fn leave(&mut self, frame: u64, most: u64) -> Vec<(T, u64)> {
        let mut over = self.bytes.saturating_sub(most);
        let gone = self.waiting.iter().take_while(|w| {
            let goes = over > 0 || frame.saturating_sub(w.2) >= WAIT;
            over = over.saturating_sub(w.1);
            goes
        });
        let gone = gone.count();
        let gone: Vec<(T, u64)> = self.waiting.drain(..gone).map(|(thing, size, _)| (thing, size)).collect();
        self.bytes -= gone.iter().map(|g| g.1).sum::<u64>();
        gone
    }
}

/// The most bytes and batches on their way to the letting-go thread.
const QUEUED_BYTES: u64 = 64 << 20;
const QUEUED_BATCHES: u64 = 256;
/// The host gives each buffer whole steps of this many bytes.
const STEP: u64 = 64 << 10;

/// The bytes `count` buffers of `bytes` in all take of the host at least.
pub(crate) fn held_bytes(count: usize, bytes: u64) -> u64 {
    bytes.max(count as u64 * STEP)
}

/// What a letting-go thread has before it, and what it had no room for since the start.
#[derive(Clone, Copy, Default)]
pub(crate) struct Before {
    pub(crate) bytes: u64,
    pub(crate) batches: u64,
    pub(crate) refused: u64,
}

/// A leaf lock, held for the counting alone.
#[derive(Default)]
struct Queued(Mutex<Before>);

impl Queued {
    fn now(&self) -> MutexGuard<'_, Before> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Counts a batch of `bytes` in, if there is room. One big batch goes alone.
    fn enter(&self, bytes: u64) -> bool {
        let mut b = self.now();
        let room = (b.bytes == 0 || b.bytes + bytes <= QUEUED_BYTES) && b.batches < QUEUED_BATCHES;
        if room {
            b.bytes += bytes;
            b.batches += 1;
        } else {
            b.refused += 1;
        }
        room
    }

    fn left(&self, bytes: u64) {
        let mut b = self.now();
        b.bytes -= bytes;
        b.batches -= 1;
    }
}

type Batch = (Box<dyn Send>, u64);

/// A thread that drops what it is sent, in order.
struct LetsGo {
    to: Sender<Batch>,
    queued: Arc<Queued>,
}

impl LetsGo {
    fn start() -> std::io::Result<LetsGo> {
        let (to, from) = std::sync::mpsc::channel::<Batch>();
        let queued = Arc::new(Queued::default());
        let done = Arc::clone(&queued);
        std::thread::Builder::new().name("larp-let-go".into()).spawn(move || {
            while let Ok((batch, bytes)) = from.recv() {
                drop(batch);
                done.left(bytes);
            }
        })?;
        Ok(LetsGo { to, queued })
    }

    /// Sends `batch` (`bytes` of the host's memory); without room it is dropped here, as it was before the thread.
    fn send(&self, batch: Box<dyn Send>, bytes: u64) {
        if !self.queued.enter(bytes) {
            drop(batch);
            return;
        }
        // The thread ends with the process: a send that fails has the batch in its error, dropped here.
        if self.to.send((batch, bytes)).is_err() {
            self.queued.left(bytes);
        }
    }
}

static THREAD: OnceLock<Option<LetsGo>> = OnceLock::new();

/// What waits to be let go now, for the memory report.
#[cfg(feature = "diagnostics")]
pub(crate) fn before() -> Before {
    THREAD.get().and_then(Option::as_ref).map_or_else(Before::default, |t| *t.queued.now())
}

/// Lets `gone` go (`bytes` of the host's memory) on a thread no frame waits for. Call with no lock held: without the
/// thread, or with too much before it, they go here.
pub(crate) fn later<T: Send + 'static>(gone: Vec<T>, bytes: u64) {
    if gone.is_empty() {
        return;
    }
    let thread = THREAD.get_or_init(|| {
        LetsGo::start().inspect_err(|e| tracing::warn!(error = %e, "no thread to let host buffers go on")).ok()
    });
    match thread {
        Some(thread) => thread.send(Box::new(gone), bytes),
        None => drop(gone),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    #[test]
    fn what_waits_is_taken_again_and_leaves_in_time() {
        let mut s = Surplus::new();
        assert!(s.give("a", 4 * MB, 10, 8 * MB).is_none());
        assert!(s.give("b", 4 * MB, 11, 8 * MB).is_none());
        assert_eq!(s.give("c", MB, 11, 8 * MB), Some("c"), "no more than may wait");
        assert_eq!(s.take(4 * MB), Some("b"), "the last that came");
        assert_eq!(s.take(MB), None);
        assert!(s.leave(10 + WAIT - 1, 8 * MB).is_empty());
        assert_eq!(s.leave(10 + WAIT, 8 * MB), [("a", 4 * MB)]);
        assert_eq!((s.bytes, s.waiting.len()), (0, 0));
    }

    #[test]
    fn a_card_that_filled_up_gets_the_oldest_back_at_once() {
        let mut s = Surplus::new();
        for (i, name) in ["a", "b", "c"].into_iter().enumerate() {
            assert!(s.give(name, 4 * MB, i as u64, 12 * MB).is_none());
        }
        assert_eq!(s.leave(3, 5 * MB), [("a", 4 * MB), ("b", 4 * MB)]);
        assert_eq!(s.leave(3, 0), [("c", 4 * MB)]);
        assert_eq!(s.bytes, 0);
    }

    #[test]
    fn a_giver_that_read_an_older_frame_keeps_the_order() {
        let mut s = Surplus::new();
        assert!(s.give("late", 1, 100, 9).is_none());
        assert!(s.give("early", 1, 40, 9).is_none());
        assert!(s.leave(40 + WAIT, 9).is_empty());
        assert_eq!(s.leave(100 + WAIT, 9).len(), 2);
    }

    #[test]
    fn what_may_wait_follows_the_cards_room() {
        assert_eq!(waits_with(None, 128 * MB), 0);
        assert_eq!(waits_with(Some(0), 128 * MB), 0);
        assert_eq!(waits_with(Some(64 * MB), 128 * MB), 32 * MB);
        assert_eq!(waits_with(Some(8 << 30), 128 * MB), 128 * MB);
    }

    /// Says on which thread it went.
    struct Told(std::sync::mpsc::Sender<std::thread::ThreadId>);
    impl Drop for Told {
        fn drop(&mut self) {
            let _ = self.0.send(std::thread::current().id());
        }
    }

    #[test]
    fn it_goes_on_another_thread_and_here_when_too_much_is_before_it() {
        let (told, hear) = std::sync::mpsc::channel();
        later(vec![Told(told.clone())], STEP);
        assert_ne!(hear.recv_timeout(std::time::Duration::from_secs(10)).unwrap(), std::thread::current().id());

        // A thread held up by its first batch: what does not fit goes where it is given.
        struct Holds(std::sync::mpsc::Receiver<()>);
        impl Drop for Holds {
            fn drop(&mut self) {
                let _ = self.0.recv();
            }
        }
        let (go, wait) = std::sync::mpsc::channel();
        let thread = LetsGo::start().unwrap();
        thread.send(Box::new(Holds(wait)), QUEUED_BYTES);
        thread.send(Box::new(Told(told.clone())), 1);
        assert_eq!(hear.recv_timeout(std::time::Duration::from_secs(10)).unwrap(), std::thread::current().id());
        let held = *thread.queued.now();
        assert_eq!((held.bytes, held.batches, held.refused), (QUEUED_BYTES, 1, 1));
        go.send(()).unwrap();
        // Done with it, there is room again.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while thread.queued.now().bytes > 0 && std::time::Instant::now() < until {
            std::thread::yield_now();
        }
        thread.send(Box::new(Told(told)), 1);
        assert_ne!(hear.recv_timeout(std::time::Duration::from_secs(10)).unwrap(), std::thread::current().id());
    }

    #[test]
    fn small_buffers_count_by_what_the_host_gives_them() {
        assert_eq!(held_bytes(2048, 8 * MB), 128 * MB);
        assert_eq!(held_bytes(1, 8 * MB), 8 * MB);
    }
}
