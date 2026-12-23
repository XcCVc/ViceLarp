# Not for the main branch: the generator's tests with a catcher for what crashes them.
import sys
p = 'crates/larp-gpu/src/mvfg/pictures.rs'; s = open(p, encoding='utf-8').read()
def rep(a, b):
    global s
    assert s.count(a) == 1, (s.count(a), a); s = s.replace(a, b)
rep('''    fn new() -> Option<Card> {
''', '''    fn new() -> Option<Card> {
        caught::install();
        caught::note("asks for a device");
''')
rep('''        match Shared::new(&self.device, shader) {
''', '''        let _made = caught::Span::new("makes passes");
        match Shared::new(&self.device, shader) {
''')
rep('''        let value = VALUE.fetch_add(1, Relaxed) + 1;
''', '''        let value = VALUE.fetch_add(1, Relaxed) + 1;
        let _ran = caught::Span::new("records and runs a list");
''')
s += '''
mod caught {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use std::time::Instant;

    use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
        GetModuleHandleExW,
    };

    static LOG: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
    static BEGAN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

    pub(super) fn note(what: &str) {
        let at = BEGAN.get_or_init(Instant::now).elapsed().as_millis();
        let who = std::thread::current().name().unwrap_or("?").rsplit("::").next().unwrap_or("?").to_string();
        let mut log = LOG.lock().unwrap_or_else(|e| e.into_inner());
        if log.len() == 60 {
            log.pop_front();
        }
        log.push_back(format!("{at} ms {who}: {what}"));
    }

    pub(super) struct Span(&'static str);
    impl Span {
        pub(super) fn new(what: &'static str) -> Span {
            note(&format!("{what} ..."));
            Span(what)
        }
    }
    impl Drop for Span {
        fn drop(&mut self) {
            note(&format!("{}: done", self.0));
        }
    }

    unsafe extern "system" fn on(info: *mut EXCEPTION_POINTERS) -> i32 {
        static SEEN: AtomicU32 = AtomicU32::new(0);
        // SAFETY: the system passes the exception being dispatched.
        unsafe {
            let r = &*(*info).ExceptionRecord;
            if r.ExceptionCode != EXCEPTION_ACCESS_VIOLATION || SEEN.fetch_add(1, Relaxed) >= 3 {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            let at = r.ExceptionAddress as usize;
            let mut module = std::ptr::null_mut();
            let mut name = [0u16; 260];
            let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
            let known = GetModuleHandleExW(flags, at as *const u16, &mut module) != 0;
            let n = if known { GetModuleFileNameW(module, name.as_mut_ptr(), 260) as usize } else { 0 };
            eprintln!(
                "CAUGHT at {at:#x} = {}+{:#x}, kind {} of address {:#x}, on thread {:?}",
                String::from_utf16_lossy(&name[..n]),
                at.wrapping_sub(module as usize),
                r.ExceptionInformation[0],
                r.ExceptionInformation[1],
                std::thread::current().name(),
            );
            if let Ok(log) = LOG.try_lock() {
                for line in log.iter() {
                    eprintln!("CAUGHT after {line}");
                }
            }
            for line in std::backtrace::Backtrace::force_capture().to_string().lines() {
                eprintln!("CAUGHT stack {line}");
            }
        }
        EXCEPTION_CONTINUE_SEARCH
    }

    pub(super) fn install() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        // SAFETY: the handler reads the exception and lets it go on.
        ONCE.call_once(|| unsafe {
            AddVectoredExceptionHandler(1, Some(on));
        });
    }
}
'''
open(p, 'w', encoding='utf-8').write(s)
