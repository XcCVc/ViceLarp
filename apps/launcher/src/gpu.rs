//! The graphics card the game will run on, as `larp.exe` picks it (the
//! first high-performance hardware adapter), and what that means for the
//! console and settings the launcher recommends.

/// The card the launcher found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub vendor: u32,
    pub device: u32,
    /// Memory of its own, in MB.
    pub vram_mb: u64,
    /// The driver package's version as DXGI gives it (`a.b.c.d` in four
    /// 16-bit parts, [`Card::driver_text`]): the number larp's pipeline
    /// folders are named by. None when Windows does not say.
    pub driver: Option<u64>,
}

pub const AMD: u32 = 0x1002;
pub const NVIDIA: u32 = 0x10de;
pub const INTEL: u32 = 0x8086;

/// The line `larp setup` draws: Series X from 15 GiB of the card's own
/// memory (16 GB cards report a little under 16,384 MB), Series S below.
pub const SERIES_X_FROM_MB: u64 = 15 * 1024;

impl Card {
    pub fn vendor_name(&self) -> &'static str {
        match self.vendor {
            AMD => "AMD",
            NVIDIA => "NVIDIA",
            INTEL => "Intel",
            _ => "Other",
        }
    }

    /// The driver's version as Windows shows it (`32.0.21001.9024`), as
    /// the Shaders card names it (`crate::prep::protocol::Card`).
    pub fn driver_text(&self) -> Option<String> {
        let driver = self.driver?;
        Some(crate::prep::protocol::Card { adapter: "", driver, mode: "" }.driver_text())
    }

    /// The AMD generation, by PCI device id (as `larp_gpu::amdgen`).
    pub fn amd_generation(&self) -> Option<&'static str> {
        (self.vendor == AMD)
            .then(|| amd_generation(self.device))
            .flatten()
    }

    /// One line about the card for the home page.
    pub fn summary(&self) -> String {
        let generation = self
            .amd_generation()
            .map(|g| format!(", {g}"))
            .unwrap_or_default();
        format!(
            "{} ({}{generation}), {:.1} GB of its own memory",
            self.name,
            self.vendor_name(),
            self.vram_mb as f64 / 1024.0
        )
    }

}

/// The AMD generation of a PCI device id; `None` for ids outside the known
/// ranges.
pub fn amd_generation(device: u32) -> Option<&'static str> {
    match device {
        0x7310..=0x737f => Some("RDNA 1"),
        0x73a0..=0x73ef | 0x73ff | 0x7420..=0x743f => Some("RDNA 2"),
        // 0x73f0: the RX 7600M XT, a Navi 33 inside Navi 23's ids.
        0x73f0 | 0x7440..=0x749f => Some("RDNA 3"),
        0x7500..=0x75ff => Some("RDNA 4"),
        _ => None,
    }
}

/// An RX 9070, 9070 XT or 9070 GRE (Navi 48), by its device id.
pub fn is_rx9070(vendor: u32, device: u32) -> bool {
    vendor == AMD && device == 0x7550
}

/// The first high-performance hardware adapter, and the primary display's
/// refresh rate.
#[cfg(windows)]
pub fn detect() -> (Option<Card>, Option<u32>) {
    (first_card(), refresh_hz())
}

/// The preview's stand-in: an RX 9070 XT on a 165 Hz display, or with
/// `LARPCITY_PREVIEW_CARD=4gb` an RX 6500 XT (4 GB) on a 60 Hz one, or
/// with `LARPCITY_PREVIEW_CARD=laptop` a laptop card with a long name on a
/// 240 Hz one, or with `LARPCITY_PREVIEW_CARD=old` an RX 580 or `gtx1650` a
/// GTX 1650, which need an option on for the game (`crate::cardcheck`), or
/// with `tooold` an R9 200, which can't run it.
#[cfg(not(windows))]
pub fn detect() -> (Option<Card>, Option<u32>) {
    if std::env::var("LARPCITY_PREVIEW_CARD").as_deref() == Ok("old") {
        let card = Card {
            name: "AMD Radeon RX 580 2048SP".into(),
            vendor: AMD,
            device: 0x6fdf,
            vram_mb: 8_162,
            driver: Some(PREVIEW_DRIVER),
        };
        return (Some(card), Some(60));
    }
    if std::env::var("LARPCITY_PREVIEW_CARD").as_deref() == Ok("tooold") {
        let card = Card {
            name: "AMD Radeon R9 200 Series".into(),
            vendor: AMD,
            device: 0x67b1,
            vram_mb: 4_078,
            driver: Some(PREVIEW_DRIVER),
        };
        return (Some(card), Some(60));
    }
    if std::env::var("LARPCITY_PREVIEW_CARD").as_deref() == Ok("gtx1650") {
        let card = Card {
            name: "NVIDIA GeForce GTX 1650".into(),
            vendor: NVIDIA,
            device: 0x1f82,
            vram_mb: 3_996,
            driver: Some(PREVIEW_DRIVER),
        };
        return (Some(card), Some(60));
    }
    if std::env::var("LARPCITY_PREVIEW_CARD").as_deref() == Ok("4gb") {
        let card = Card {
            name: "AMD Radeon RX 6500 XT".into(),
            vendor: AMD,
            device: 0x743f,
            vram_mb: 4_080,
            driver: Some(PREVIEW_DRIVER),
        };
        return (Some(card), Some(60));
    }
    if std::env::var("LARPCITY_PREVIEW_CARD").as_deref() == Ok("laptop") {
        let card = Card {
            name: "NVIDIA GeForce RTX 5090 D Laptop GPU".into(),
            vendor: NVIDIA,
            device: 0x2c58,
            vram_mb: 24_463,
            driver: Some(PREVIEW_DRIVER),
        };
        return (Some(card), Some(240));
    }
    let card = Card {
        name: "AMD Radeon RX 9070 XT".into(),
        vendor: AMD,
        device: 0x7550,
        vram_mb: 16_304,
        driver: Some(PREVIEW_DRIVER),
    };
    (Some(card), Some(165))
}

/// The preview card's driver: 32.0.21001.9024.
#[cfg(not(windows))]
const PREVIEW_DRIVER: u64 = 0x0020_0000_5209_2340;

/// The driver of the card [`detect`] finds, as larp names its pipelines'
/// folder by it (DXGI's `CheckInterfaceSupport`, the driver package's
/// version): a driver update changes it. Asks Windows only, makes no
/// device. None when Windows does not say.
#[cfg(windows)]
pub fn driver() -> Option<u64> {
    first_adapter()?.1.driver
}

/// The preview's stand-in driver.
#[cfg(not(windows))]
pub fn driver() -> Option<u64> {
    Some(PREVIEW_DRIVER)
}

/// The PC's own memory in GiB, rounded down as `larp.exe` counts it for its
/// compile workers (`larp_gpu::pipeline::make::total_ram_gib`); none when
/// Windows does not say.
#[cfg(windows)]
pub fn ram_gib() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: a sized MEMORYSTATUSEX the call fills in.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    (status.ullTotalPhys > 0).then_some(status.ullTotalPhys >> 30)
}

/// Not known off Windows (the preview).
#[cfg(not(windows))]
pub fn ram_gib() -> Option<u64> {
    None
}

#[cfg(windows)]
fn first_card() -> Option<Card> {
    first_adapter().map(|(_, card)| card)
}

/// The first high-performance hardware adapter and what the launcher shows
/// of it: the card the game runs on, and the one the FSR pre-check asks
/// about (`crate::fsrprobe`).
#[cfg(windows)]
pub fn first_adapter() -> Option<(windows::Win32::Graphics::Dxgi::IDXGIAdapter1, Card)> {
    adapters(1).pop()
}

/// `D3D12CreateDevice`.
#[cfg(windows)]
pub type CreateDevice = unsafe extern "system" fn(
    *mut std::ffi::c_void,
    windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL,
    *const windows::core::GUID,
    *mut *mut std::ffi::c_void,
) -> windows::core::HRESULT;

/// `D3D12CreateDevice` of Windows' own `d3d12.dll`, never of one beside the
/// launcher; for the checks' own processes (`crate::fsrprobe`,
/// `crate::cardcheck`): the launcher's window never loads Direct3D 12. The
/// library stays loaded: a driver it brings in may still have threads
/// ending.
#[cfg(windows)]
pub fn d3d12_create() -> Result<CreateDevice, String> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    use windows::core::{HSTRING, s};
    // SAFETY: a system library by name.
    let d3d12 = unsafe { LoadLibraryExW(&HSTRING::from("d3d12.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .map_err(|e| format!("Windows' d3d12.dll could not be loaded (0x{:08X})", e.code().0 as u32))?;
    // SAFETY: a loaded module and a terminated name.
    let create = unsafe { GetProcAddress(d3d12, s!("D3D12CreateDevice")) }.ok_or("d3d12.dll has no D3D12CreateDevice")?;
    // SAFETY: D3D12CreateDevice is of this signature (d3d12.h).
    Ok(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateDevice>(create) })
}

/// The PC's hardware adapters, the high-performance ones first as larp.exe
/// goes through them, `max` at most.
#[cfg(windows)]
pub fn adapters(max: usize) -> Vec<(windows::Win32::Graphics::Dxgi::IDXGIAdapter1, Card)> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS,
        DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIDevice, IDXGIFactory6,
    };
    use windows::core::Interface;
    let mut found = Vec::new();
    // SAFETY: plain DXGI queries on objects this function owns.
    unsafe {
        let Ok(factory) = CreateDXGIFactory2::<IDXGIFactory6>(DXGI_CREATE_FACTORY_FLAGS(0)) else {
            return found;
        };
        for i in 0..16 {
            let Ok(adapter) = factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(
                i,
                DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
            ) else {
                break;
            };
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let end = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            // The driver package's version, as larp reads it for its
            // pipeline folders (shared by the card's D3D9 to D3D12 drivers).
            let driver = adapter.CheckInterfaceSupport(&IDXGIDevice::IID).ok().map(|v| v as u64);
            let card = Card {
                name: String::from_utf16_lossy(&desc.Description[..end])
                    .trim()
                    .to_owned(),
                vendor: desc.VendorId,
                device: desc.DeviceId,
                vram_mb: (desc.DedicatedVideoMemory >> 20) as u64,
                driver,
            };
            found.push((adapter, card));
            if found.len() >= max {
                break;
            }
        }
    }
    found
}

/// The primary display's refresh rate now (also read by the Tools page's
/// "This PC" panel, `crate::telemetry`).
#[cfg(windows)]
pub fn refresh_hz() -> Option<u32> {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    use windows::core::PCWSTR;
    // SAFETY: a query of the primary display into a zeroed DEVMODEW of the
    // size its dmSize names.
    unsafe {
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = size_of::<DEVMODEW>() as u16;
        let ok = EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut mode).as_bool();
        let hz = mode.dmDisplayFrequency;
        (ok && (24..=1000).contains(&hz)).then_some(hz)
    }
}

/// The primary display's size in pixels now (`crate::fitscreen`).
#[cfg(windows)]
pub fn display_size() -> Option<(u32, u32)> {
    use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    use windows::core::PCWSTR;
    // SAFETY: a query of the primary display into a zeroed DEVMODEW of the
    // size its dmSize names.
    unsafe {
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = size_of::<DEVMODEW>() as u16;
        let ok = EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut mode).as_bool();
        let size = (mode.dmPelsWidth, mode.dmPelsHeight);
        (ok && (320..=16_384).contains(&size.0) && (200..=16_384).contains(&size.1)).then_some(size)
    }
}

/// The preview's stand-in, beside [`detect`]'s: 2560x1440, or 1920x1080
/// with `LARPCITY_PREVIEW_CARD=4gb`, or 2560x1600 with `laptop`.
#[cfg(not(windows))]
pub fn display_size() -> Option<(u32, u32)> {
    match std::env::var("LARPCITY_PREVIEW_CARD").as_deref() {
        Ok("4gb") => Some((1920, 1080)),
        Ok("laptop") => Some((2560, 1600)),
        _ => Some((2560, 1440)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(vendor: u32, device: u32, vram_mb: u64) -> Card {
        Card {
            name: "card".into(),
            vendor,
            device,
            vram_mb,
            driver: None,
        }
    }

    #[test]
    fn the_rx_9070_is_rdna4() {
        // RX 9070 / 9070 XT: Navi 48, 16 GB (reported a little under 16,384 MB).
        let c = card(AMD, 0x7550, 16_304);
        assert_eq!(c.amd_generation(), Some("RDNA 4"));
    }

    #[test]
    fn an_rx_9070_is_told_from_its_neighbours() {
        assert!(is_rx9070(AMD, 0x7550));
        // An RX 9060 XT, an RX 7900 XTX, and the id under another maker.
        assert!(!is_rx9070(AMD, 0x7590) && !is_rx9070(AMD, 0x744c) && !is_rx9070(NVIDIA, 0x7550));
    }

    #[test]
    fn generations_by_device_id() {
        assert_eq!(amd_generation(0x731f), Some("RDNA 1"));
        assert_eq!(amd_generation(0x73bf), Some("RDNA 2"));
        assert_eq!(amd_generation(0x744c), Some("RDNA 3"));
        assert_eq!(amd_generation(0x73f0), Some("RDNA 3"));
        assert_eq!(amd_generation(0x7590), Some("RDNA 4"));
        assert_eq!(amd_generation(0x1638), None);
        assert_eq!(card(NVIDIA, 0x7550, 1).amd_generation(), None);
    }

    #[test]
    fn the_driver_reads_as_windows_shows_it() {
        let mut c = card(AMD, 0x7550, 16_304);
        assert_eq!(c.driver_text(), None);
        c.driver = Some(0x0020_0000_5209_2340);
        assert_eq!(c.driver_text().as_deref(), Some("32.0.21001.9024"));
    }
}
