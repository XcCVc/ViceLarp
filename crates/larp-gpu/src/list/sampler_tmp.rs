//! Throwaway: samples the stacks of chosen threads, for a profile on a runner. Goes with the
//! branch's last commit.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[repr(C, align(16))]
struct Context([u8; 1232]);

unsafe extern "system" {
    fn GetCurrentThread() -> *mut c_void;
    fn QueryThreadCycleTime(h: *mut c_void, n: *mut u64) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn DuplicateHandle(a: *mut c_void, h: *mut c_void, b: *mut c_void, out: *mut *mut c_void, access: u32, inherit: i32, options: u32) -> i32;
    fn SuspendThread(h: *mut c_void) -> u32;
    fn ResumeThread(h: *mut c_void) -> u32;
    fn GetThreadContext(h: *mut c_void, c: *mut Context) -> i32;
    fn RtlLookupFunctionEntry(pc: u64, base: *mut u64, history: *mut c_void) -> *mut c_void;
    fn RtlVirtualUnwind(kind: u32, base: u64, pc: u64, f: *mut c_void, c: *mut Context, data: *mut *mut c_void, frame: *mut u64, p: *mut c_void) -> *mut c_void;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetModuleHandleExW(flags: u32, name: *const u16, out: *mut *mut c_void) -> i32;
    fn GetModuleFileNameW(m: *mut c_void, out: *mut u16, n: u32) -> u32;
}
#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetThreadDescription(h: *mut c_void, name: *mut *mut u16) -> i32;
    fn CreateToolhelp32Snapshot(what: u32, process: u32) -> *mut c_void;
    fn Thread32First(s: *mut c_void, e: *mut [u32; 7]) -> i32;
    fn Thread32Next(s: *mut c_void, e: *mut [u32; 7]) -> i32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> *mut c_void;
    fn GetThreadId(h: *mut c_void) -> u32;
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcessId() -> u32;
    fn CloseHandle(h: *mut c_void) -> i32;
}

/// The process's other threads, by name, but this one.
fn others(known: &mut std::collections::HashSet<u32>) {
    let mut threads = THREADS.lock().unwrap();
    // SAFETY: plain calls; the entry is a THREADENTRY32 of its size.
    unsafe {
        known.insert(GetCurrentThreadId());
        known.extend(threads.iter().map(|t| GetThreadId(t.0 as _)));
        let all = CreateToolhelp32Snapshot(4, 0);
        let mut e = [28u32, 0, 0, 0, 0, 0, 0];
        let mut more = Thread32First(all, &mut e);
        while more != 0 {
            if e[3] == GetCurrentProcessId() && known.insert(e[2]) {
                let h = OpenThread(0x1F_FFFF, 0, e[2]);
                let mut name = std::ptr::null_mut();
                let mut said = String::from("~");
                if GetThreadDescription(h, &mut name) >= 0 && !name.is_null() {
                    let n = (0..64).take_while(|&i| *name.add(i) != 0).count();
                    said += &String::from_utf16_lossy(std::slice::from_raw_parts(name, n)).replace(' ', "_");
                }
                said += &format!("(priority_{})", e[4] as i32);
                if !h.is_null() {
                    threads.push((h as usize, Box::leak(said.into_boxed_str())));
                }
            }
            more = Thread32Next(all, &mut e);
        }
        CloseHandle(all);
    }
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(ms: u32) -> u32;
}

const DEPTH: usize = 28;
type Sample = (&'static str, std::time::Instant, [u64; DEPTH], usize);
/// (what, the thread's handle in [`THREADS`], from, to, the thread's cycles in it).
type Span = (&'static str, usize, std::time::Instant, std::time::Instant, u64);
/// What took long.
static SLOW: Mutex<Vec<Span>> = Mutex::new(Vec::new());

thread_local! {
    static MINE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many of [`cycles`] a thread that does not stop has in a microsecond.
pub(super) fn cycles_a_microsecond() -> f64 {
    static N: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        // SAFETY: the processor's own clock, which the threads' cycles are counted by.
        let clock = || unsafe { std::arch::x86_64::_rdtsc() };
        let (at, from) = (std::time::Instant::now(), clock());
        std::thread::sleep(std::time::Duration::from_millis(100));
        (clock() - from) as f64 / at.elapsed().as_micros() as f64
    })
}

pub(super) fn cycles() -> u64 {
    let mut n = 0;
    // SAFETY: a plain query.
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut n) };
    n
}

/// `f`, noted with what all threads did in it if it takes `most` microseconds.
pub(super) fn span<T>(what: &'static str, most: u128, f: impl FnOnce() -> T) -> T {
    let (from, before) = (std::time::Instant::now(), cycles());
    let t = f();
    let to = std::time::Instant::now();
    if (to - from).as_micros() >= most {
        SLOW.lock().unwrap().push((what, MINE.get(), from, to, cycles() - before));
    }
    t
}

/// The export of `module` at or before `rva`.
fn export(module: u64, rva: u32) -> Option<String> {
    static KNOWN: Mutex<Vec<(u64, Vec<(u32, String)>)>> = Mutex::new(Vec::new());
    let mut known = KNOWN.lock().unwrap();
    if !known.iter().any(|k| k.0 == module) {
        // SAFETY: a loaded image's own headers and table of exports.
        let list = unsafe {
            let at = |rva: u32| (module + u64::from(rva)) as *const u32;
            let pe = *at(0x3C);
            let table = *at(pe + 0x88);
            let mut list = Vec::new();
            if table != 0 {
                let (n, functions, names, places) = (*at(table + 24), *at(table + 28), *at(table + 32), *at(table + 36));
                for i in 0..n {
                    let place = *at(places).cast::<u16>().add(i as usize);
                    let name = std::ffi::CStr::from_ptr(at(*at(names).add(i as usize)).cast());
                    list.push((*at(functions).add(usize::from(place)), name.to_string_lossy().into_owned()));
                }
            }
            list.sort();
            list
        };
        known.push((module, list));
    }
    let list = &known.iter().find(|k| k.0 == module)?.1;
    list[..list.partition_point(|e| e.0 <= rva)].last().map(|e| e.1.clone())
}

static THREADS: Mutex<Vec<(usize, &'static str)>> = Mutex::new(Vec::new());
/// Only while a thread does what is measured.
pub(super) static ON: AtomicBool = AtomicBool::new(false);
static OVER: AtomicBool = AtomicBool::new(false);

pub(super) fn wanted() -> bool {
    std::env::var_os("PERF_SAMPLE").is_some()
}

pub(super) fn this_thread(what: &'static str) {
    let mut h = std::ptr::null_mut();
    // SAFETY: plain calls.
    unsafe { DuplicateHandle(GetCurrentProcess(), GetCurrentThread(), GetCurrentProcess(), &mut h, 0, 0, 2) };
    THREADS.lock().unwrap().push((h as usize, what));
    MINE.set(h as usize);
}

pub(super) fn start() -> std::thread::JoinHandle<Vec<Sample>> {
    OVER.store(false, Relaxed);
    THREADS.lock().unwrap().clear();
    std::thread::spawn(|| {
        let mut all: Vec<Sample> = Vec::with_capacity(1 << 20);
        // SAFETY: a plain call.
        unsafe { timeBeginPeriod(1) };
        let (mut known, mut rounds) = (Default::default(), 0u32);
        while !OVER.load(Relaxed) {
            std::thread::sleep(std::time::Duration::from_micros(500));
            rounds += 1;
            if rounds % 128 == 0 {
                others(&mut known);
            }
            if !ON.load(Relaxed) || all.len() + 256 > all.capacity() {
                continue;
            }
            let threads = THREADS.lock().unwrap();
            for &(h, what) in threads.iter() {
                all.push((what, std::time::Instant::now(), [0; DEPTH], h));
                let out = &mut all.last_mut().unwrap().2;
                let mut c = Context([0; 1232]);
                // SAFETY: a stopped thread's registers and stack, read without allocating.
                unsafe {
                    c.0.as_mut_ptr().add(0x30).cast::<u32>().write(0x10_000B);
                    if SuspendThread(h as _) == u32::MAX {
                        continue;
                    }
                    if GetThreadContext(h as _, &mut c) != 0 {
                        for slot in out.iter_mut() {
                            let pc = c.0.as_ptr().add(0xF8).cast::<u64>().read();
                            if pc == 0 {
                                break;
                            }
                            *slot = pc;
                            let mut base = 0;
                            let f = RtlLookupFunctionEntry(pc, &mut base, std::ptr::null_mut());
                            if f.is_null() {
                                let sp = c.0.as_ptr().add(0x98).cast::<u64>().read();
                                if sp == 0 || sp % 8 != 0 {
                                    break;
                                }
                                c.0.as_mut_ptr().add(0xF8).cast::<u64>().write((sp as *const u64).read());
                                c.0.as_mut_ptr().add(0x98).cast::<u64>().write(sp + 8);
                                continue;
                            }
                            let (mut data, mut frame) = (std::ptr::null_mut(), 0);
                            RtlVirtualUnwind(0, base, pc, f, &mut c, &mut data, &mut frame, std::ptr::null_mut());
                        }
                    }
                    ResumeThread(h as _);
                }
            }
        }
        all
    })
}

/// Writes the samples: a line each, the thread, then the frames as module and offset.
pub(super) fn stop(sampler: std::thread::JoinHandle<Vec<Sample>>, name: &str) {
    OVER.store(true, Relaxed);
    let all = sampler.join().unwrap();
    use std::io::Write;
    let mut out = std::io::BufWriter::new(std::fs::File::create(format!("stacks-{name}.txt")).unwrap());
    // SAFETY: a plain call.
    let own = unsafe { GetModuleHandleW(std::ptr::null()) } as u64;
    let mut known = std::collections::HashMap::<u64, String>::new();
    let mut say = |pc: u64| {
        known
            .entry(pc)
            .or_insert_with(|| {
                let mut m = std::ptr::null_mut();
                // SAFETY: plain calls.
                unsafe {
                    if GetModuleHandleExW(6, pc as *const u16, &mut m) == 0 {
                        return "?+0".into();
                    }
                    if m as u64 == own {
                        return format!("exe+{:x}", pc - own);
                    }
                    let mut path = [0u16; 260];
                    let n = GetModuleFileNameW(m, path.as_mut_ptr(), 260) as usize;
                    let path = String::from_utf16_lossy(&path[..n]);
                    let name = export(m as u64, (pc - m as u64) as u32).unwrap_or_default();
                    format!("{}!{name}+{:x}", path.rsplit('\\').next().unwrap(), pc - m as u64)
                }
            })
            .clone()
    };
    let mut line = |out: &mut dyn Write, before: &str, s: &Sample| {
        write!(out, "{before}{}", s.0).unwrap();
        for (i, &pc) in s.2.iter().take_while(|p| **p != 0).enumerate() {
            // A caller's frame is the instruction before its return address.
            write!(out, " {}", say(if i == 0 { pc } else { pc - 1 })).unwrap();
        }
        writeln!(out).unwrap();
    };
    for s in all.iter().filter(|s| !s.0.starts_with('~')) {
        line(&mut out, "", s);
    }
    let mut slow = std::mem::take(&mut *SLOW.lock().unwrap());
    eprintln!("SLOW {name} {}", slow.len());
    slow.sort_by_key(|s| std::cmp::Reverse(s.3 - s.2));
    for (i, (what, h, from, to, cycles)) in slow.iter().take(60).enumerate() {
        writeln!(out, "@span {i} {what} {} {}", (*to - *from).as_micros(), cycles / 1000).unwrap();
        for s in all.iter().filter(|s| *from <= s.1 && s.1 <= *to) {
            line(&mut out, if s.3 == *h { "@own-" } else { "@" }, s);
        }
    }
    eprintln!("SAMPLES {name} {}", all.len());
}
