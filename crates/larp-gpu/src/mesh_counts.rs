//! What the mesh draws of a card without mesh shaders cost (`crate::draw::meshemu`), and how many
//! groups its indirect ones ask for, which only the card knows when it runs them.
//!
//! Indirect draws share memory for what they write, and each takes what its real count needs
//! there. How many of them may share is decided when they are recorded, by what each may ask for
//! at most. That is read from their past: the pass that makes a draw's arguments notes the real
//! count in a slot of [`slots`], and [`frame`] takes the notes of what has run, once a present. It
//! waits for nothing: a note is whole when its words and the draw's number give its last word, and
//! one that is not yet is looked at again at the next present.
//!
//! A draw is known again by its mesh program and the title address of its arguments ([`Draw`]). One
//! that is known is expected to ask for ([`Counts::expected`]) the most it asked for in the last
//! [`WINDOW`] to twice that, times [`FACTOR`], and never for less than the most any draw of its
//! program ever did: a draw that nothing was seen of for seconds comes back whole when the camera
//! turns.
//!
//! One that is not known, or whose count was not read yet, is expected to ask for that most of its
//! program. The title puts the arguments of about a third of its draws elsewhere each frame, so
//! those are never known; each a run of its own, they made four in five of a frame's waits. What
//! the draws of a run ask for together is far below what is expected of them (each may be the
//! largest of its program), so one larger than all before it finds room. A draw of a program that
//! nothing was read of shares with none.
//!
//! [`forget`] is for when the past says little: at a jump of the camera, a change of the picture's
//! size, and after a second without an indirect mesh draw (a loading screen). No draw is known then,
//! and until notes of draws recorded since are read, each is expected to ask for [`FACTOR`] times
//! its program's most. The jump is seen at the title's upscaler dispatch, which is recorded behind
//! the frame's geometry, so the draws of that one frame are still taken by what was seen before it.
//!
//! When groups are lost all the same, [`line`] says how many, and all draws that shared the memory
//! are expected to ask for twice as much from then on. The line also has the frames that forgot,
//! and the most waits one frame had.
//!
//! A list counts for itself ([`ListCounts`]) and adds that up when it is closed, so what it counted
//! is of the frame it is closed in.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::FastMap;
use crate::hostmem::Pool;

/// What is counted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum What {
    /// Mesh draws with their number of groups from the title, and those groups.
    Direct,
    DirectGroups,
    /// Indirect ones, the records they have, and of them those nothing was known of.
    Indirect,
    Records,
    Unknown,
    Dispatches,
    Waits,
    /// Draws recorded in their place.
    Draws,
    /// Host lists more than without the runs' parts of their own.
    Lists,
    /// Bytes of output, and the groups indirect draws asked for (both of these when read back).
    Bytes,
    Asked,
    /// Groups that found no memory, and the draws they are of.
    Lost,
    Losing,
    /// Runs that had a first, a second, a third and a tenth draw.
    First,
    Second,
    Third,
    Tenth,
    /// Runs begun though nothing of the title's stood behind the draw before, for want of room.
    NoRoom,
    /// The most [`What::Waits`] between two presents, and the presents by which what was known was
    /// forgotten.
    MostWaits,
    Forgot,
}

const KINDS: usize = What::Forgot as usize + 1;
static COUNTS: [AtomicU64; KINDS] = [const { AtomicU64::new(0) }; KINDS];

/// Counts for the process: what [`frame`] sees, once a present, and what lists add up.
fn count(what: What, n: u64) {
    COUNTS[what as usize].fetch_add(n, Ordering::Relaxed);
}

/// What one host list counted since it was last closed. As `crate::draw::ListDrawCounts`: only the
/// thread that records the list writes it, so a bump is a load and a store on lines of its own.
/// Nothing on a card with mesh shaders, whose lists never count.
#[derive(Default)]
pub(crate) struct ListCounts(OnceLock<Box<Own>>);

#[repr(align(64))]
struct Own([AtomicU64; KINDS]);

impl ListCounts {
    pub(crate) fn count(&self, what: What, n: u64) {
        let own = self.0.get_or_init(|| Box::new(Own([const { AtomicU64::new(0) }; KINDS])));
        let counter = &own.0[what as usize];
        counter.store(counter.load(Ordering::Relaxed) + n, Ordering::Relaxed);
    }

    /// Adds the counts to the process's and zeroes them: when the list is closed, and dropped.
    pub(crate) fn flush(&self) {
        let Some(own) = self.0.get() else { return };
        for (all, own) in COUNTS.iter().zip(&own.0) {
            let n = own.swap(0, Ordering::Relaxed);
            if n != 0 {
                all.fetch_add(n, Ordering::Relaxed);
            }
        }
    }
}

impl Drop for ListCounts {
    fn drop(&mut self) {
        self.flush();
    }
}

#[cfg(test)]
pub(crate) fn counted(what: What) -> u64 {
    COUNTS[what as usize].load(Ordering::Relaxed)
}

/// [`What::Waits`] at the last present, less what [`line`] took since (wrapping).
static WAITS_THEN: AtomicU64 = AtomicU64::new(0);

/// A frame ends: whether it had the most waits.
fn waits_of_a_frame() {
    let now = COUNTS[What::Waits as usize].load(Ordering::Relaxed);
    let then = WAITS_THEN.swap(now, Ordering::Relaxed);
    COUNTS[What::MostWaits as usize].fetch_max(now.wrapping_sub(then), Ordering::Relaxed);
}

/// Every count, from zero again.
fn taken() -> [u64; KINDS] {
    let counts = std::array::from_fn(|i| COUNTS[i].swap(0, Ordering::Relaxed));
    WAITS_THEN.fetch_sub(counts[What::Waits as usize], Ordering::Relaxed);
    counts
}

/// Logs what the mesh draws of the last `frames` frames were, beside the frame-rate line.
pub(crate) fn line(frames: f64) {
    let counts = taken();
    if counts[What::Direct as usize] + counts[What::Indirect as usize] > 0 {
        tracing::info!("{}", line_of(&counts, frames));
    }
}

fn line_of(counts: &[u64; KINDS], frames: f64) -> String {
    let n = |what: What| counts[what as usize];
    let each = |what: What| n(what) as f64 / frames;
    // (A run is counted at each of these draws, so at a line's edge a later one may stand alone.)
    let runs = |from: What, to: What| n(from).saturating_sub(n(to)) as f64 / frames;
    format!(
        "mesh draws without mesh shaders, per frame: {:.1} direct ({:.0} groups), {:.1} indirect ({:.1} records, \
         {:.0} groups; {:.1} of them not known from before); {:.1} dispatches, {:.1} waits, {:.1} MB written, {:.1} \
         host lists more; runs of 1 draw: {:.1}, of 2: {:.1}, of 3 to 9: {:.1}, of 10 and more: {:.1}, begun for want \
         of room: {:.1}. Since the last line: at most {} waits in one frame, counts forgotten in {} frames, groups \
         lost: {} of {} draws",
        each(What::Direct),
        each(What::DirectGroups),
        each(What::Indirect),
        each(What::Records),
        each(What::Asked),
        each(What::Unknown),
        each(What::Dispatches),
        each(What::Waits),
        each(What::Bytes) / 1e6,
        each(What::Lists),
        runs(What::First, What::Second),
        runs(What::Second, What::Third),
        runs(What::Third, What::Tenth),
        each(What::Tenth),
        each(What::NoRoom),
        n(What::MostWaits),
        n(What::Forgot),
        n(What::Lost),
        n(What::Losing),
    )
}

/// An indirect mesh draw from frame to frame: its mesh program, and where the title has its
/// arguments. (One whose arguments are elsewhere each frame is not known, which [`line`] shows.)
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Draw {
    pub(crate) program: u64,
    pub(crate) arguments: u64,
}

/// The most a draw asked for is kept for this long to twice as long.
const WINDOW: Duration = Duration::from_secs(4);
/// Without an indirect mesh draw for this long, what was known is forgotten.
const IDLE: Duration = Duration::from_secs(1);
/// How many times what a draw asked for it may ask for next, and the most losses make of it.
const FACTOR: u32 = 4;
const FACTOR_MOST: u32 = 64;
/// A draw that is not known is expected to ask for this part of `least` ([`Counts::expected`]) at
/// the least, however few groups its program ever asked for.
const LEAST_PART: u32 = 8;

/// Notes in flight at most: some thousands of draws a frame for the frames the card is behind. (A
/// note whose slot is another draw's before it is read teaches nothing, and without any every draw
/// would be a run of its own.)
const SLOTS: u32 = 1 << 16;
/// A slot's words: the groups asked for, those that found a place, where it is and how large
/// (`crate::draw::meshemu`'s units), and all of them with the draw's number, exclusive or.
const NOTE: usize = 5;
const SLOT_BYTES: u64 = 32;

/// What is known of a draw.
struct Known {
    /// The most groups it asked for since the window last turned, and in the one before; none
    /// where nothing was read.
    most: [Option<u32>; 2],
    factor: u32,
}

/// What is known of a mesh program.
struct Program {
    /// The most groups a draw of it ever asked for.
    most: u32,
    /// [`Counts::epoch`] when a draw of it was last recorded whose note was read.
    epoch: u32,
}

/// A draw recorded whose note was not read yet.
#[derive(Clone, Copy)]
struct Recorded {
    number: u32,
    draw: Draw,
    /// The run it shares memory in.
    run: u32,
    group_bytes: u32,
    epoch: u32,
}

struct Counts {
    draws: FastMap<Draw, Known>,
    /// The mesh programs a note was read of, for good.
    programs: FastMap<u64, Program>,
    recorded: Vec<Recorded>,
    /// The draws whose notes were read last, with the groups each asked for and got.
    landed: Vec<(Recorded, u32, u32)>,
    /// Where those got them: the run, the first unit and how many.
    #[cfg(test)]
    places: Vec<(u32, u32, u32)>,
    /// Runs that lost groups, while draws of theirs are in `recorded`.
    losing: Vec<u32>,
    /// The number of the last draw recorded, from 1 on.
    last: u32,
    /// The draws recorded since the last frame ended of which nothing was known.
    unknown: u64,
    /// Moved by [`Counts::forget`]: notes of draws recorded before teach nothing after.
    epoch: u32,
    /// Something was forgotten since the last frame ended.
    forgot: bool,
    turned: Instant,
    /// [`Counts::last`] when it was last seen to move, and when.
    moved: (u32, Instant),
}

impl Counts {
    fn new(now: Instant) -> Counts {
        Counts {
            draws: FastMap::default(),
            programs: FastMap::default(),
            recorded: Vec::new(),
            landed: Vec::new(),
            #[cfg(test)]
            places: Vec::new(),
            losing: Vec::new(),
            last: 0,
            unknown: 0,
            epoch: 0,
            forgot: false,
            turned: now,
            moved: (0, now),
        }
    }

    /// The groups `draw` may ask for now, at least one: `least` where its program never asked for
    /// any. None for a draw of a program that nothing is known of.
    fn expected(&self, draw: Draw, least: u32) -> Option<u32> {
        let program = self.programs.get(&draw.program)?;
        let floor = if program.most == 0 { least } else { program.most };
        let groups = match self.draws.get(&draw) {
            Some(known) => {
                let most = known.most.iter().flatten().max().copied().unwrap_or(0);
                most.saturating_mul(known.factor).max(floor)
            }
            None => {
                let times = if program.epoch == self.epoch { 1 } else { FACTOR };
                floor.saturating_mul(times).max(least / LEAST_PART)
            }
        };
        Some(groups.max(1))
    }

    fn knows(&self, draw: Draw) -> bool {
        self.draws.contains_key(&draw)
    }

    fn record(&mut self, draw: Draw, run: u32, group_bytes: u32) -> u32 {
        self.last = self.last.wrapping_add(1).max(1);
        if !self.knows(draw) {
            self.unknown += 1;
        }
        self.recorded.push(Recorded { number: self.last, draw, run, group_bytes, epoch: self.epoch });
        self.last
    }

    fn forget(&mut self) {
        self.forgot |= !self.draws.is_empty();
        self.draws.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    /// Takes the notes that are whole, `read` giving the words of a draw's slot.
    fn take(&mut self, read: impl Fn(u32) -> [u32; NOTE]) {
        let Counts { recorded, landed, last, .. } = self;
        landed.clear();
        recorded.retain(|r| {
            // (Its slot is another draw's: the list it is in never ran, or the card is far behind.)
            if last.wrapping_sub(r.number) >= SLOTS {
                return false;
            }
            let [asked, placed, at, units, check] = read(r.number);
            if check ^ asked ^ placed ^ at ^ units != r.number {
                return true;
            }
            landed.push((*r, asked, placed));
            #[cfg(test)]
            self.places.push((r.run, at, units));
            false
        });
        for &(r, asked, placed) in &self.landed {
            count(What::Asked, u64::from(asked));
            count(What::Bytes, u64::from(placed) * u64::from(r.group_bytes));
            if placed < asked {
                count(What::Lost, u64::from(asked - placed));
                count(What::Losing, 1);
                if !self.losing.contains(&r.run) {
                    self.losing.push(r.run);
                }
            }
        }
        for &(r, asked, _) in &self.landed {
            // (One new here has the epoch of the draw read, be that now's or not.)
            let program = self.programs.entry(r.draw.program).or_insert(Program { most: 0, epoch: r.epoch });
            program.most = asked.max(program.most);
            if r.epoch != self.epoch {
                continue;
            }
            program.epoch = r.epoch;
            let known = self.draws.entry(r.draw).or_insert(Known { most: [None; 2], factor: FACTOR });
            known.most[0] = known.most[0].max(Some(asked));
            if self.losing.contains(&r.run) {
                known.factor = (known.factor * 2).min(FACTOR_MOST);
            }
        }
        let Counts { losing, recorded, .. } = self;
        losing.retain(|run| recorded.iter().any(|r| r.run == *run));
    }

    /// A frame ends at `now`.
    fn pass(&mut self, now: Instant) {
        if self.moved.0 != self.last {
            self.moved = (self.last, now);
        } else if !self.draws.is_empty() && now.saturating_duration_since(self.moved.1) >= IDLE {
            self.forget();
        }
        count(What::Unknown, std::mem::take(&mut self.unknown));
        if std::mem::take(&mut self.forgot) {
            count(What::Forgot, 1);
        }
        if now.saturating_duration_since(self.turned) >= WINDOW {
            self.turned = now;
            self.draws.retain(|_, known| {
                known.most = [None, known.most[0]];
                known.factor = (known.factor / 2).max(FACTOR);
                known.most[1].is_some()
            });
        }
    }
}

fn counts() -> MutexGuard<'static, Counts> {
    static ALL: OnceLock<Mutex<Counts>> = OnceLock::new();
    ALL.get_or_init(|| Mutex::new(Counts::new(Instant::now()))).lock().unwrap_or_else(|e| e.into_inner())
}

/// The notes, in memory the CPU maps: the card writes each once and reads none.
struct Slots {
    _buffer: ID3D12Resource,
    gpu: u64,
    words: *const u32,
}
// SAFETY: a D3D12 object is free-threaded, and the mapped words are only read, as volatiles.
unsafe impl Send for Slots {}
// SAFETY: as above.
unsafe impl Sync for Slots {}

static MADE: OnceLock<Option<Slots>> = OnceLock::new();

fn slots() -> Option<&'static Slots> {
    MADE.get_or_init(|| {
        let bytes = u64::from(SLOTS) * SLOT_BYTES;
        let made = crate::host::host().and_then(|host| host.shared_buffer(Pool::Bind, bytes));
        let Some((buffer, words)) = made else {
            tracing::error!(bytes, "mesh draws: no memory for the counts of indirect ones, those are dropped");
            return None;
        };
        // SAFETY: a live buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        Some(Slots { _buffer: buffer, gpu, words: words.cast() })
    })
    .as_ref()
}

/// The groups `draw` may ask for ([`Counts::expected`]), and whether it is known itself.
pub(crate) fn expected(draw: Draw, least: u32) -> (Option<u32>, bool) {
    let counts = counts();
    (counts.expected(draw, least), counts.knows(draw))
}

/// A number for a run whose indirect draws share memory.
pub(crate) fn run() -> u32 {
    static LAST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    LAST.fetch_add(1, Ordering::Relaxed)
}

/// `draw` is recorded in `run`, of groups that write `group_bytes` bytes: its number, and the
/// address of the slot its note goes to.
pub(crate) fn record(draw: Draw, run: u32, group_bytes: u32) -> Option<(u32, u64)> {
    let slots = slots()?;
    let number = counts().record(draw, run, group_bytes);
    Some((number, slots.gpu + u64::from(number % SLOTS) * SLOT_BYTES))
}

/// A frame was presented at `now`: takes the notes of what has run since the last. Once a present;
/// makes nothing.
pub(crate) fn frame(now: Instant) {
    waits_of_a_frame();
    let Some(Some(slots)) = MADE.get() else { return };
    let mut counts = counts();
    let lost = COUNTS[What::Lost as usize].load(Ordering::Relaxed);
    counts.take(|number| {
        let at = (number % SLOTS) as usize * (SLOT_BYTES as usize / 4);
        // SAFETY: within the mapped slots, which live as long as the process. The card may write
        // them meanwhile: the last word tells a whole note.
        std::array::from_fn(|i| unsafe { slots.words.add(at + i).read_volatile() })
    });
    counts.pass(now);
    drop(counts);
    if COUNTS[What::Lost as usize].load(Ordering::Relaxed) > lost {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                "mesh draws: indirect ones asked for more groups than there is memory for, the rest are missing in the \
                 picture (said once; the line of mesh draws counts them)"
            );
        });
    }
}

/// What was seen of the draws so far says nothing of the next ones (the module's text).
pub(crate) fn forget() {
    counts().forget();
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// [`frame`] at `now`; where the draws noted since the last call have their places: the run,
    /// the first unit and how many.
    pub(crate) fn frame_at(now: Instant) -> Vec<(u32, u32, u32)> {
        frame(now);
        std::mem::take(&mut counts().places)
    }

    /// Nothing was ever seen of any program.
    pub(crate) fn begin() {
        let mut counts = counts();
        counts.forget();
        counts.programs.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAST: u32 = 10;

    /// The draws of a frame, with the groups each asks for and gets: recorded in one run, and
    /// noted.
    fn ran(counts: &mut Counts, run: u32, draws: &[(Draw, u32, u32)]) {
        let notes: Vec<(u32, u32, u32)> =
            draws.iter().map(|&(draw, asked, placed)| (counts.record(draw, run, 100), asked, placed)).collect();
        counts.take(|number| {
            let &(_, asked, placed) = notes.iter().find(|n| n.0 == number).expect("a draw recorded");
            [asked, placed, 7, 9, number ^ asked ^ placed ^ 7 ^ 9]
        });
    }

    fn draw(program: u64, arguments: u64) -> Draw {
        Draw { program, arguments }
    }

    #[test]
    fn a_draw_is_expected_to_ask_for_more_than_it_did_and_never_for_nothing() {
        let (start, a) = (Instant::now(), draw(1, 0x100));
        let mut counts = Counts::new(start);
        assert_eq!(counts.expected(a, LEAST), None, "not known");
        ran(&mut counts, 0, &[(a, 0, 0)]);
        assert_eq!(counts.expected(a, LEAST), Some(LEAST), "its program never asked for a group");
        assert_eq!(counts.expected(draw(1, 0x200), LEAST), Some(LEAST), "another draw of the program");
        assert_eq!(counts.expected(draw(2, 0x100), LEAST), None, "a draw of another program");
        ran(&mut counts, 1, &[(a, 3, 3)]);
        assert_eq!(counts.expected(a, LEAST), Some(3 * FACTOR));
        ran(&mut counts, 2, &[(a, 0, 0), (draw(1, 0x200), 500, 500)]);
        assert_eq!(counts.expected(a, LEAST), Some(500), "the most a draw of its program asked for");
        assert_eq!(counts.expected(draw(1, 0x200), LEAST), Some(500 * FACTOR));
    }

    #[test]
    fn what_a_draw_asked_for_is_kept_for_seconds_and_what_its_program_did_for_good() {
        let (start, a) = (Instant::now(), draw(1, 0x100));
        let mut counts = Counts::new(start);
        let step = Duration::from_millis(16);
        ran(&mut counts, 0, &[(a, 200, 200)]);
        counts.pass(start);
        let mut at = step;
        while at < 3 * WINDOW {
            ran(&mut counts, 1, &[(a, 0, 0)]);
            counts.pass(start + at);
            let expected = counts.expected(a, LEAST);
            if at < WINDOW {
                assert_eq!(expected, Some(200 * FACTOR), "at {at:?}");
            } else if at > 2 * WINDOW + step {
                assert_eq!(expected, Some(200), "at {at:?}");
            }
            at += step;
        }
    }

    #[test]
    fn a_draw_not_seen_for_two_windows_is_not_known() {
        let (start, a, b) = (Instant::now(), draw(1, 0x100), draw(1, 0x200));
        let mut counts = Counts::new(start);
        ran(&mut counts, 0, &[(a, 5, 5), (b, 5, 5)]);
        for i in 1..30 {
            ran(&mut counts, i, &[(b, 5, 5)]);
            counts.pass(start + WINDOW * i / 10);
        }
        assert_eq!((counts.knows(a), counts.expected(a, LEAST)), (false, Some(5)), "its program's most");
        assert_eq!((counts.knows(b), counts.expected(b, LEAST)), (true, Some(5 * FACTOR)));
    }

    #[test]
    fn a_jump_forgets_the_draws_and_the_notes_on_their_way() {
        let (start, a) = (Instant::now(), draw(1, 0x100));
        let mut counts = Counts::new(start);
        ran(&mut counts, 0, &[(a, 5, 5)]);
        let before = counts.record(a, 1, 100);
        counts.forget();
        let now = |counts: &Counts| (counts.knows(a), counts.expected(a, LEAST));
        assert_eq!(now(&counts), (false, Some(5 * FACTOR)), "its program's most, and more");
        counts.take(|number| [6, 6, 0, 0, number]);
        assert!(counts.recorded.is_empty(), "read: {before}");
        assert_eq!(now(&counts), (false, Some(6 * FACTOR)), "of a draw recorded before the jump");
        ran(&mut counts, 2, &[(a, 1, 1)]);
        assert_eq!(now(&counts), (true, Some(6)), "its program's most is kept");
        assert_eq!(counts.expected(draw(1, 0x200), LEAST), Some(6), "and is enough for its other draws again");
    }

    #[test]
    fn a_draw_that_is_not_known_asks_for_a_part_of_the_least_at_the_least() {
        let mut counts = Counts::new(Instant::now());
        ran(&mut counts, 0, &[(draw(1, 0x100), 1, 1), (draw(2, 0x100), 0, 0)]);
        let least = 100 * LEAST_PART;
        assert_eq!(counts.expected(draw(1, 0x200), least), Some(100), "of a program that asked for one group");
        assert_eq!(counts.expected(draw(1, 0x100), least), Some(FACTOR), "the one that did");
        assert_eq!(counts.expected(draw(2, 0x200), least), Some(least), "of a program that never asked for any");
        assert_eq!(counts.expected(draw(3, 0x100), least), None, "of a program nothing was read of");
    }

    #[test]
    fn a_second_without_indirect_draws_forgets_them() {
        let (start, a) = (Instant::now(), draw(1, 0x100));
        let mut counts = Counts::new(start);
        ran(&mut counts, 0, &[(a, 5, 5)]);
        counts.pass(start);
        counts.pass(start + IDLE / 2);
        assert!(counts.knows(a));
        counts.pass(start + IDLE);
        assert!(!counts.knows(a));
    }

    #[test]
    fn a_note_is_taken_when_it_is_whole_and_never_waited_for() {
        let (start, a) = (Instant::now(), draw(1, 0x100));
        let mut counts = Counts::new(start);
        let number = counts.record(a, 0, 100);
        // Nothing written; words of another draw's; and all but one.
        for words in [[0; NOTE], [5, 5, 0, 0, number.wrapping_sub(SLOTS)], [5, 0, 0, 0, number]] {
            counts.take(|_| words);
            assert_eq!((counts.recorded.len(), counts.expected(a, LEAST)), (1, None), "{words:?}");
        }
        counts.take(|n| [5, 5, 0, 0, n]);
        assert_eq!((counts.recorded.len(), counts.expected(a, LEAST)), (0, Some(LEAST.max(5 * FACTOR))));
        // One that never runs is dropped when its slot is another's.
        counts.record(a, 0, 100);
        for _ in 0..SLOTS {
            counts.record(a, 0, 100);
        }
        counts.take(|_| [0; NOTE]);
        assert_eq!(counts.recorded.len(), SLOTS as usize);
    }

    #[test]
    fn a_loss_doubles_what_every_draw_of_the_run_is_expected_to_ask_for() {
        let (start, a, b, c) = (Instant::now(), draw(1, 0x100), draw(2, 0x200), draw(3, 0x300));
        let mut counts = Counts::new(start);
        ran(&mut counts, 0, &[(c, 20, 20)]);
        ran(&mut counts, 1, &[(a, 20, 20), (b, 30, 10)]);
        assert_eq!(counts.expected(a, LEAST), Some(20 * 2 * FACTOR));
        assert_eq!(counts.expected(b, LEAST), Some(30 * 2 * FACTOR));
        assert_eq!(counts.expected(c, LEAST), Some(20 * FACTOR), "of another run");
        for i in 0..10 {
            ran(&mut counts, 2 + i, &[(a, 20, 19)]);
        }
        assert_eq!(counts.expected(a, LEAST), Some(20 * FACTOR_MOST));
    }

    #[test]
    fn a_loss_is_known_to_the_draws_of_its_run_read_later() {
        let (start, a, b) = (Instant::now(), draw(1, 0x100), draw(2, 0x200));
        let mut counts = Counts::new(start);
        let (first, second) = (counts.record(a, 5, 100), counts.record(b, 5, 100));
        counts.take(|n| if n == first { [9, 4, 0, 0, n ^ 9 ^ 4] } else { [0; NOTE] });
        assert_eq!(counts.losing, [5]);
        counts.take(|n| [8, 8, 0, 0, n]);
        assert_eq!(counts.expected(b, LEAST), Some(8 * 2 * FACTOR), "{second}");
        assert!(counts.losing.is_empty());
    }

    #[test]
    fn the_line_says_what_a_frame_had_and_what_was_lost() {
        let mut counts = [0; KINDS];
        let two_frames = [
            (What::Direct, 20),
            (What::DirectGroups, 200),
            (What::Indirect, 8),
            (What::Records, 10),
            (What::Unknown, 2),
            (What::Dispatches, 38),
            (What::Waits, 12),
            (What::Lists, 6),
            (What::Bytes, 5_000_000),
            (What::Asked, 900),
            (What::Lost, 7),
            (What::Losing, 3),
            (What::First, 10),
            (What::Second, 6),
            (What::Third, 4),
            (What::Tenth, 2),
            (What::NoRoom, 3),
            (What::MostWaits, 11),
            (What::Forgot, 1),
        ];
        for (what, n) in two_frames {
            counts[what as usize] = n;
        }
        assert_eq!(
            line_of(&counts, 2.0),
            "mesh draws without mesh shaders, per frame: 10.0 direct (100 groups), 4.0 indirect (5.0 records, 450 \
             groups; 1.0 of them not known from before); 19.0 dispatches, 6.0 waits, 2.5 MB written, 3.0 host lists \
             more; runs of 1 draw: 2.0, of 2: 1.0, of 3 to 9: 1.0, of 10 and more: 1.0, begun for want of room: 1.5. \
             Since the last line: at most 11 waits in one frame, counts forgotten in 1 frames, groups lost: 7 of 3 draws"
        );
    }

    #[test]
    #[ignore = "reads the process's counters; run in isolation"]
    fn a_list_adds_its_counts_up_once_when_it_is_closed_or_dropped() {
        taken();
        let waits = || counted(What::Waits);
        let list = ListCounts::default();
        list.flush();
        assert!(list.0.get().is_none(), "nothing is made for a list that counts nothing");
        list.count(What::Waits, 2);
        list.count(What::Waits, 3);
        assert_eq!(waits(), 0, "still recorded");
        list.flush();
        list.flush();
        assert_eq!(waits(), 5);
        list.count(What::Waits, 1);
        drop(list);
        assert_eq!(taken()[What::Waits as usize], 6);
    }

    /// (The counters are the process's: other tests may add to them meanwhile.)
    #[test]
    #[ignore = "reads the process's counters; run in isolation"]
    fn the_most_waits_of_a_frame_are_told_over_the_lines_edge() {
        taken();
        let frame = |waits: u64| {
            count(What::Waits, waits);
            waits_of_a_frame();
        };
        frame(0);
        taken();
        frame(3);
        frame(600);
        frame(5);
        // Two of a frame's waits are counted before the line is written, and four after.
        count(What::Waits, 2);
        let counts = taken();
        assert_eq!((counts[What::Waits as usize], counts[What::MostWaits as usize]), (610, 600));
        frame(4);
        frame(1);
        let counts = taken();
        assert_eq!((counts[What::Waits as usize], counts[What::MostWaits as usize]), (5, 6));
    }

    #[test]
    #[ignore = "reads the process's counters; run in isolation"]
    fn a_frame_that_forgets_is_counted_once_and_only_if_something_was_known() {
        let (start, a) = (Instant::now(), draw(1, 0x100));
        let mut counts = Counts::new(start);
        taken();
        let frame = |counts: &mut Counts, forgets: usize| {
            (0..forgets).for_each(|_| counts.forget());
            counts.pass(start);
            taken()[What::Forgot as usize]
        };
        assert_eq!(frame(&mut counts, 1), 0, "nothing was known");
        ran(&mut counts, 0, &[(a, 5, 5)]);
        assert_eq!(frame(&mut counts, 0), 0);
        assert_eq!(frame(&mut counts, 2), 1, "a jump that two places saw");
        assert_eq!(frame(&mut counts, 0), 0, "the frame after");
    }
}
