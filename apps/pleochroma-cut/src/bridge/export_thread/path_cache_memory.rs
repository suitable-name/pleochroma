//! Free memory as the path cache sees it, for the export thread and the viewport.
//!
//! wgpu reports limits, not free video memory, so VRAM is unknown unless [`VRAM_ENV`] sets it.
//! RAM is `MemAvailable` from `/proc/meminfo` on Linux and Android, the free physical memory
//! (`GlobalMemoryStatusEx`) on Windows and the free, inactive and speculative pages of `vm_stat`
//! on macOS; on any other system it is unknown, and unknown RAM places no cache. [`VRAM_ENV`]
//! and [`RAM_ENV`] override both, in gigabytes.

use super::round::truncated_u64;
use pleochroma::renderer::gpu_backend::MemoryHints;

/// Environment variable that sets the free video memory the placement may use, in gigabytes.
pub const VRAM_ENV: &str = "PLEOCHROMA_CACHE_VRAM_GB";

/// Environment variable that sets the available RAM the placement may use, in gigabytes.
pub const RAM_ENV: &str = "PLEOCHROMA_CACHE_RAM_GB";

/// Parses a size in gigabytes from the text of an environment variable.
#[must_use]
pub fn gigabytes(text: &str) -> Option<u64> {
    let value = text.trim().parse::<f64>().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    // A finite non-negative gigabyte count, saturating at the `u64` range.
    Some(truncated_u64(value * f64::from(1u32 << 30)))
}

/// `MemAvailable` of a `/proc/meminfo` text, in bytes.
#[cfg(any(target_os = "linux", target_os = "android", test))]
#[must_use]
pub fn meminfo_available(text: &str) -> Option<u64> {
    let line = text
        .lines()
        .find(|line| line.starts_with("MemAvailable:"))?;
    let kib = line.split_whitespace().nth(1)?.parse::<u64>().ok()?;
    Some(kib.saturating_mul(1024))
}

/// The memory a `vm_stat` text reports as available, in bytes: the free, the inactive and the
/// speculative pages. macOS hands the last two out again as soon as a program asks.
#[cfg(any(target_os = "macos", test))]
#[must_use]
pub fn vm_stat_available(text: &str) -> Option<u64> {
    let page_size = text
        .lines()
        .next()?
        .split_once("(page size of ")?
        .1
        .split_once(" bytes)")?
        .0
        .parse::<u64>()
        .ok()?;
    let line = |name: &str| text.lines().find_map(|line| line.strip_prefix(name));
    // A page count stands with a full stop behind it.
    let pages = |rest: &str| rest.trim().strip_suffix('.')?.parse::<u64>().ok();
    let free = pages(line("Pages free:")?)?;
    let inactive = pages(line("Pages inactive:")?)?;
    // A missing speculative line counts as none; one without a number does not.
    let speculative = match line("Pages speculative:") {
        Some(rest) => pages(rest)?,
        None => 0,
    };
    let available = free.saturating_add(inactive).saturating_add(speculative);
    Some(available.saturating_mul(page_size))
}

/// Physical memory that is free right now, from the two fields of a Windows memory status the
/// placement needs. `None` for a zero figure (the call did not fill the record) and for more
/// free than total memory.
#[cfg(any(windows, test))]
#[must_use]
pub fn windows_available(avail_phys: u64, total_phys: u64) -> Option<u64> {
    (avail_phys > 0 && avail_phys <= total_phys).then_some(avail_phys)
}

/// The free physical memory the operating system reports, in bytes.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn os_ram_available() -> Option<u64> {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| meminfo_available(&text))
}

/// The free physical memory the operating system reports, in bytes (`GlobalMemoryStatusEx`).
#[cfg(windows)]
fn os_ram_available() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let length = u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?;
    // SAFETY: MEMORYSTATUSEX is a plain C record of integers, for which all-zero bytes are a
    // valid value.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = length;
    // SAFETY: `status` is a record this function owns, valid for writes, and `dwLength` holds its
    // size as the API requires.
    let filled = unsafe { GlobalMemoryStatusEx(&raw mut status) };
    if filled == 0 {
        return None;
    }
    windows_available(status.ullAvailPhys, status.ullTotalPhys)
}

/// The memory the operating system can hand out, in bytes, as `vm_stat` counts it.
#[cfg(target_os = "macos")]
fn os_ram_available() -> Option<u64> {
    let output = std::process::Command::new("/usr/bin/vm_stat")
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    vm_stat_available(std::str::from_utf8(&output.stdout).ok()?)
}

/// The free physical memory the operating system reports, in bytes: unknown on this system.
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    windows
)))]
const fn os_ram_available() -> Option<u64> {
    None
}

/// Free memory for the cache placement.
///
/// Without [`VRAM_ENV`] the cache goes to system RAM, from which the GPU streams slabs.
/// Available RAM is [`RAM_ENV`], else the figure the operating system reports (`MemAvailable` on
/// Linux and Android, the free physical memory on Windows, the free, inactive and speculative
/// pages on macOS), else unknown.
/// `shared_memory` is false: whether the GPU shares system RAM is the backend's to say
/// (`GpuBackend::path_cache_shared_memory`), and a caller that places a cache in video memory sets
/// it.
#[must_use]
pub fn memory_hints() -> MemoryHints {
    let vram_free = std::env::var(VRAM_ENV).ok().and_then(|v| gigabytes(&v));
    let ram_available = std::env::var(RAM_ENV)
        .ok()
        .and_then(|v| gigabytes(&v))
        .or_else(os_ram_available);
    MemoryHints {
        vram_free,
        ram_available,
        shared_memory: false,
    }
}
