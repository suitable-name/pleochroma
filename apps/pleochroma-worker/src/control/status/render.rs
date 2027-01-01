//! The own render lane as the status shows it, and the capacity footer of the Render computers
//! page.

use super::ServeInfo;
use crate::cli::ComputeMode;
use pleochroma_net::admin::status::{
    CapacitySummary, OwnRenderStatus, RenderComputerStatus, RenderHardware, RenderMode, WorkerId,
};
use std::thread;

/// The thread count of the own lane: the setting, or the machine's when it is 0.
fn effective_threads(threads: usize) -> u32 {
    let count = if threads == 0 {
        thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get)
    } else {
        threads
    };
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The own lane as a row of the render computers list and as the "Render on this computer" block.
///
/// `name` is the name this coordinator is shown under (read when the status is built, so
/// a rename shows at once), `gpu` the graphics card's name when one is in use.
#[must_use]
pub fn own_lane(
    info: &ServeInfo,
    name: &str,
    gpu: Option<&str>,
    busy: bool,
    rate: Option<f64>,
) -> (RenderComputerStatus, OwnRenderStatus) {
    let threads = effective_threads(info.threads);
    let (hardware, mode) = match info.compute_mode {
        ComputeMode::OnlyCpu => (RenderHardware::Cpu, RenderMode::CpuOnly),
        ComputeMode::OnlyGpu => (RenderHardware::Gpu, RenderMode::GpuOnly),
        ComputeMode::Hybrid => (
            if gpu.is_some() {
                RenderHardware::GpuAndCpu
            } else {
                RenderHardware::Cpu
            },
            RenderMode::GpuAndCpu,
        ),
    };
    let uses_gpu = mode != RenderMode::CpuOnly;
    let uses_threads = mode != RenderMode::GpuOnly;
    let gpu_name = if uses_gpu {
        gpu.unwrap_or_default().to_owned()
    } else {
        String::new()
    };
    let row_threads = if uses_threads { threads } else { 0 };
    let mut parts: Vec<String> = Vec::new();
    if !gpu_name.is_empty() {
        parts.push(gpu_name.clone());
    }
    if uses_threads {
        parts.push(format!("{threads} threads"));
    }
    let row = RenderComputerStatus {
        id: WorkerId(0),
        name: name.to_owned(),
        fingerprint: String::new(),
        own_lane: true,
        hardware,
        hardware_name: gpu_name,
        threads: row_threads,
        slots: 1,
        busy: u32::from(busy),
        rate,
        platform: "This computer".to_owned(),
        connected_since: None,
        activity: if busy {
            "Rendering".to_owned()
        } else {
            String::new()
        },
        address: None,
        source_differs: false,
    };
    let own = OwnRenderStatus {
        enabled: info.render,
        mode,
        threads: u32::try_from(info.threads).ok().filter(|t| *t != 0),
        hardware: parts.join(" \u{b7} "),
        busy,
    };
    (row, own)
}

/// The largest picture, as width and height, that holds at most `pixels` pixels in 16:9
/// (`(0, 0)` for none).
#[must_use]
pub fn picture_size(pixels: u32) -> (u32, u32) {
    let wide = u64::from(pixels) * 16 / 9;
    let width = u32::try_from(wide.isqrt()).unwrap_or(u32::MAX);
    let height = u64::from(width) * 9 / 16;
    (width, u32::try_from(height).unwrap_or(u32::MAX))
}

/// The Render computers footer: the own lane (if it renders) plus what joined.
#[must_use]
pub fn capacity(
    own: Option<&RenderComputerStatus>,
    joined_gpus: u32,
    joined_threads: u32,
    max_pixels: u32,
) -> CapacitySummary {
    let own_gpu = own.is_some_and(|row| !row.hardware_name.is_empty());
    let (max_width, max_height) = picture_size(max_pixels);
    CapacitySummary {
        gpus: joined_gpus.saturating_add(u32::from(own_gpu)),
        threads: joined_threads.saturating_add(own.map_or(0, |row| row.threads)),
        max_width,
        max_height,
    }
}
