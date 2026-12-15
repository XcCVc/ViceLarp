//! The first lines of a run's log: which larp this is and what it runs on.
//!
//! `play.log` is the run's standard output, so these are plain lines in its
//! column form, said before anything else: a report then starts with the
//! build, the system, the processor and the memory, whatever the player
//! believes they installed. The card's line (`gpu`) follows from the host
//! device once it has chosen an adapter (`larp-gpu` `host.rs`).
//!
//! Nothing here names the user or the machine: no computer or account name,
//! no serial numbers, no addresses. A `LARP_*` variable whose value is a
//! path is listed by its name alone.

use std::path::Path;

/// The release this executable was built as (`LARP_BUILD` at compile time),
/// or "dev".
pub fn build_name() -> &'static str {
    match option_env!("LARP_BUILD") {
        Some(name) if !name.trim().is_empty() => name.trim(),
        _ => "dev",
    }
}

/// The source commit `build.rs` found (`LARP_COMMIT`, else git's), or
/// "unknown".
pub fn commit() -> &'static str {
    match option_env!("LARP_COMMIT_BUILT") {
        Some(commit) if !commit.trim().is_empty() => commit.trim(),
        _ => "unknown",
    }
}

/// Which of the release lines a build name belongs to, where the name says
/// so (`v1.3.0-amd`, `linux-v1.3.0`, `nv-v1.1.9`).
fn flavor(build: &str) -> &'static str {
    let name = build.to_ascii_lowercase();
    let has = |word: &str| name.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| part == word);
    if name == "dev" {
        "a development build, not a release"
    } else if has("amd") {
        "AMD build"
    } else if has("linux") {
        "Linux build"
    } else if has("nv") || has("nvidia") {
        "NVIDIA build"
    } else {
        "release line not named by the build"
    }
}

/// `larp ...`: the build's name, its release line and its commit.
fn larp_line(build: &str, commit: &str) -> String {
    format!("larp           build {build} ({}), commit {commit}", flavor(build))
}

/// `exe ...`: the program's size and SHA-256, to compare with a release's
/// published file.
fn exe_line(exe: Option<(u64, [u8; 32])>) -> String {
    match exe {
        Some((bytes, hash)) => {
            let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
            format!("exe            larp.exe {bytes} bytes, SHA-256 {hex}")
        }
        None => "exe            larp.exe could not be read for its SHA-256".to_owned(),
    }
}

/// What the system says of itself.
#[derive(Default)]
pub struct System {
    /// `(major, minor, build)` of Windows, or of the Windows that Wine shows.
    pub windows: Option<(u32, u32, u32)>,
    /// Under Wine: its version, its build id, and the host's system and release.
    pub wine: Option<Wine>,
    pub cpu: Option<String>,
    pub logical_processors: Option<usize>,
    /// Physical memory and commit limit (memory and page file), bytes.
    pub memory: Option<(u64, u64)>,
}

#[derive(Default)]
pub struct Wine {
    pub version: String,
    pub build_id: Option<String>,
    pub host: Option<(String, String)>,
}

fn os_line(system: &System) -> String {
    let windows = match system.windows {
        Some((major, minor, build)) => format!("Windows {major}.{minor} build {build}"),
        None => "version unknown".to_owned(),
    };
    match &system.wine {
        None => format!("os             {windows}"),
        Some(wine) => {
            let mut line = format!("os             Wine {}", wine.version);
            // Proton and other builds name themselves in the build id.
            if let Some(id) = wine.build_id.as_deref().filter(|id| !id.is_empty() && *id != wine.version) {
                line.push_str(&format!(" ({id})"));
            }
            if let Some((system, release)) = &wine.host {
                line.push_str(&format!(" on {system} {release}"));
            }
            line.push_str(&format!("; shown to the program as {windows}"));
            line
        }
    }
}

fn cpu_line(system: &System) -> String {
    let name = system.cpu.as_deref().map(str::trim).filter(|n| !n.is_empty()).unwrap_or("model unknown");
    match system.logical_processors {
        Some(n) => format!("cpu            {name}, {n} logical processors"),
        None => format!("cpu            {name}"),
    }
}

fn memory_line(system: &System) -> String {
    match system.memory {
        Some((physical, commit)) => format!(
            "memory         {} MB of RAM; commit limit {} MB (RAM and page file)",
            physical >> 20,
            commit >> 20
        ),
        None => "memory         unknown".to_owned(),
    }
}

/// Whether a variable's value is (or holds) a path, which may name the user.
fn is_path(value: &str) -> bool {
    value.contains(['\\', '/']) || value.as_bytes().get(1) == Some(&b':')
}

/// `launch ...`: the run's options, and the `LARP_*` variables set, by name
/// and value except where the value is a path.
fn launch_line(options: &str, env: &[(String, String)]) -> String {
    let mut vars: Vec<String> = env
        .iter()
        .filter(|(name, _)| name.starts_with("LARP_"))
        .map(|(name, value)| if is_path(value) { format!("{name}=<path>") } else { format!("{name}={value}") })
        .collect();
    vars.sort();
    let vars = if vars.is_empty() { "no LARP_* variable set".to_owned() } else { vars.join(" ") };
    format!("launch         {options}; {vars}")
}

/// The header's lines, in the order they are said.
fn lines(build: &str, commit: &str, exe: Option<(u64, [u8; 32])>, system: &System, options: &str, env: &[(String, String)]) -> Vec<String> {
    vec![
        larp_line(build, commit),
        exe_line(exe),
        os_line(system),
        cpu_line(system),
        memory_line(system),
        launch_line(options, env),
    ]
}

/// Says the header, and keeps the build's line for the summary of a run
/// that crashes. `options` are `larp run`'s own, in words.
pub fn print(options: &str) {
    let exe = std::env::current_exe().ok();
    let env: Vec<(String, String)> = std::env::vars_os()
        .map(|(name, value)| (name.to_string_lossy().into_owned(), value.to_string_lossy().into_owned()))
        .collect();
    let system = system();
    // A benchmark's result names the processor (`larp_core::bench`).
    if let Some(cpu) = system.cpu.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        larp_core::runinfo::set("cpu", cpu);
    }
    larp_core::runinfo::set("larp", format!("build {} ({}), commit {}", build_name(), flavor(build_name()), commit()));
    for line in lines(build_name(), commit(), exe.as_deref().and_then(hash_file), &system, options, &env) {
        println!("{line}");
    }
}

/// A file's size and SHA-256.
fn hash_file(path: &Path) -> Option<(u64, [u8; 32])> {
    let bytes = std::fs::read(path).ok()?;
    Some((bytes.len() as u64, larp_core::sha256::digest(&bytes)))
}

/// The processor's name as it gives it (CPUID's brand string).
#[cfg(target_arch = "x86_64")]
pub(super) fn cpu_name() -> Option<String> {
    use std::arch::x86_64::__cpuid;
    if __cpuid(0x8000_0000).eax < 0x8000_0004 {
        return None;
    }
    let mut bytes = Vec::with_capacity(48);
    for leaf in 0x8000_0002u32..=0x8000_0004 {
        let r = __cpuid(leaf);
        for reg in [r.eax, r.ebx, r.ecx, r.edx] {
            bytes.extend_from_slice(&reg.to_le_bytes());
        }
    }
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let name = String::from_utf8_lossy(&bytes[..end]);
    // The string is padded, and some have runs of spaces inside.
    Some(name.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[cfg(not(target_arch = "x86_64"))]
pub(super) fn cpu_name() -> Option<String> {
    None
}

#[cfg(windows)]
fn system() -> System {
    use std::ffi::{CStr, c_char};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    /// `RTL_OSVERSIONINFOW`.
    #[repr(C)]
    struct OsVersion {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OsVersion) -> i32;
    }
    let mut version =
        OsVersion { size: size_of::<OsVersion>() as u32, major: 0, minor: 0, build: 0, platform: 0, service_pack: [0; 128] };
    // SAFETY: fills the structure, whose size it is told.
    let windows = (unsafe { RtlGetVersion(&mut version) } >= 0).then_some((version.major, version.minor, version.build));

    // SAFETY: plain lookups in ntdll, always loaded; Wine's exports take no
    // arguments or two places for a pointer each, and return strings that
    // live as long as the process.
    let wine = unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        let text = |p: *const c_char| (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned());
        let lookup = |name: &CStr| if ntdll.is_null() { None } else { GetProcAddress(ntdll, name.as_ptr().cast()) };
        if !larp_core::wine::on_wine() {
            None
        } else if let Some(f) = lookup(c"wine_get_version") {
            type Get = unsafe extern "C" fn() -> *const c_char;
            type GetHost = unsafe extern "C" fn(*mut *const c_char, *mut *const c_char);
            let version = text(std::mem::transmute::<_, Get>(f)()).unwrap_or_else(|| "version unknown".to_owned());
            let build_id = lookup(c"wine_get_build_id").and_then(|f| text(std::mem::transmute::<_, Get>(f)()));
            let host = lookup(c"wine_get_host_version").and_then(|f| {
                let (mut system, mut release) = (std::ptr::null(), std::ptr::null());
                std::mem::transmute::<_, GetHost>(f)(&mut system, &mut release);
                Some((text(system)?, text(release)?))
            });
            Some(Wine {
                version,
                build_id,
                host,
            })
        } else {
            // The version exports were hidden, but the independent kernel32
            // Wine marker is still present.
            Some(Wine { version: "unknown (Wine version export hidden)".to_owned(), build_id: None, host: None })
        }
    };

    // SAFETY: fills the structure, whose size it is told.
    let memory = unsafe {
        let mut status: MEMORYSTATUSEX = std::mem::zeroed();
        status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        (GlobalMemoryStatusEx(&mut status) != 0).then_some((status.ullTotalPhys, status.ullTotalPageFile))
    };
    System {
        windows,
        wine,
        cpu: cpu_name(),
        logical_processors: std::thread::available_parallelism().ok().map(std::num::NonZeroUsize::get),
        memory,
    }
}

#[cfg(not(windows))]
fn system() -> System {
    System {
        cpu: cpu_name(),
        logical_processors: std::thread::available_parallelism().ok().map(std::num::NonZeroUsize::get),
        ..System::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_names_its_release_line() {
        assert_eq!(flavor("v1.3.0-amd"), "AMD build");
        assert_eq!(flavor("v1.2.6-rc.2-AMD"), "AMD build");
        assert_eq!(flavor("linux-v1.3.0"), "Linux build");
        assert_eq!(flavor("nv-v1.1.9"), "NVIDIA build");
        assert_eq!(flavor("v1.1.8-NVIDIA"), "NVIDIA build");
        assert_eq!(flavor("dev"), "a development build, not a release");
        // No guess where the name does not say: `v1.2.6-rc.2` is not "an NVIDIA build".
        assert_eq!(flavor("v1.2.6-rc.2"), "release line not named by the build");
        // A word inside another is not the word.
        assert_eq!(flavor("v2-envy"), "release line not named by the build");
    }

    #[test]
    fn the_header_starts_with_the_build_and_names_the_system() {
        let system = System {
            windows: Some((10, 0, 26100)),
            wine: None,
            cpu: Some("AMD Ryzen 7 7800X3D 8-Core Processor".to_owned()),
            logical_processors: Some(16),
            memory: Some((32 << 30, 40 << 30)),
        };
        let env = [
            ("LARP_PROMPTS".to_owned(), "keys".to_owned()),
            ("PATH".to_owned(), r"C:\Windows".to_owned()),
            ("LARP_DATA_DIR".to_owned(), r"D:\Users\Somebody\Larp\data".to_owned()),
            ("LARP_CONTROLS".to_owned(), "mnk".to_owned()),
        ];
        let lines = lines("v1.3.0-amd", "0123456789ab", Some((3, sha256(b"abc"))), &system, "--console series-s --execute", &env);
        assert_eq!(
            lines,
            [
                "larp           build v1.3.0-amd (AMD build), commit 0123456789ab",
                "exe            larp.exe 3 bytes, SHA-256 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                "os             Windows 10.0 build 26100",
                "cpu            AMD Ryzen 7 7800X3D 8-Core Processor, 16 logical processors",
                "memory         32768 MB of RAM; commit limit 40960 MB (RAM and page file)",
                "launch         --console series-s --execute; LARP_CONTROLS=mnk LARP_DATA_DIR=<path> LARP_PROMPTS=keys",
            ]
        );
        // Every line keeps the log's column: a name, then text from column 16.
        for line in &lines {
            assert!(line.len() > 15 && line.as_bytes()[14] == b' ' && line.as_bytes()[15] != b' ', "{line}");
        }
        // No path from the environment, so no user name with it.
        assert!(!lines.join("\n").contains("Somebody"));
    }

    #[test]
    fn the_os_line_names_wine_and_its_host() {
        let mut system = System {
            windows: Some((10, 0, 19045)),
            wine: Some(Wine {
                version: "10.0".to_owned(),
                build_id: Some("wine-10.0-proton-12".to_owned()),
                host: Some(("Linux".to_owned(), "6.12.9".to_owned())),
            }),
            ..System::default()
        };
        assert_eq!(
            os_line(&system),
            "os             Wine 10.0 (wine-10.0-proton-12) on Linux 6.12.9; shown to the program as Windows 10.0 build 19045"
        );
        system.wine = Some(Wine { version: "9.0".to_owned(), build_id: Some("9.0".to_owned()), host: None });
        assert_eq!(os_line(&system), "os             Wine 9.0; shown to the program as Windows 10.0 build 19045");
    }

    #[test]
    fn what_the_system_does_not_say_is_said_as_unknown() {
        let lines = lines("dev", "unknown", None, &System::default(), "no option", &[]);
        assert_eq!(
            lines,
            [
                "larp           build dev (a development build, not a release), commit unknown",
                "exe            larp.exe could not be read for its SHA-256",
                "os             version unknown",
                "cpu            model unknown",
                "memory         unknown",
                "launch         no option; no LARP_* variable set",
            ]
        );
    }

    #[test]
    fn this_machine_gives_every_fact() {
        let system = system();
        assert!(system.logical_processors.is_some_and(|n| n > 0));
        #[cfg(windows)]
        {
            assert!(system.windows.is_some_and(|(major, _, build)| major >= 6 && build > 0));
            assert!(system.memory.is_some_and(|(physical, commit)| physical > 0 && commit > 0));
        }
        #[cfg(target_arch = "x86_64")]
        assert!(system.cpu.is_some_and(|name| !name.is_empty() && !name.contains("  ")));
    }
}
