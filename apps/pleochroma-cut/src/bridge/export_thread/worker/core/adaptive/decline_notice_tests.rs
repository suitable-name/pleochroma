//! The decline notice and the CPU fallback of the adaptive (live) caller of the cached GPU
//! entry, through `split_pass::trace_here`.

use super::{
    super::decline_notice_tests::{FIRST, SECOND, SIZE, notices, with_cached_ctx},
    cpu_pass::PassEnd,
    split_pass::trace_here,
};
use glam::Vec3;
use pleochroma::renderer::{
    adaptive::{LiveTiles, Pass},
    gpu_backend::GpuAccumulate,
};
use std::{cell::OnceCell, sync::atomic::AtomicBool};

/// What the two passes of one render left behind.
struct Live {
    notices: Vec<&'static str>,
    ends: [PassEnd; 2],
    gpu_usable: bool,
    sum: Vec<Vec3>,
    half: Vec<Vec3>,
}

/// Two passes of one render whose cached GPU calls report `script` in turn; `gpu_usable` is
/// what the render starts with.
fn live(gpu_usable: bool, script: &[GpuAccumulate]) -> Live {
    with_cached_ctx(true, script, |ctx, run| {
        let mut gpu_usable = gpu_usable;
        let cancel = AtomicBool::new(false);
        let pixels = (SIZE * SIZE) as usize;
        let (mut sum, mut half) = (vec![Vec3::ZERO; pixels], vec![Vec3::ZERO; pixels]);
        let tables = OnceCell::new();
        let ends = [0, 2].map(|first_sample| {
            let pass = Pass {
                first_sample,
                spp: 2,
                live: LiveTiles::all(SIZE, SIZE, 8),
            };
            trace_here(
                ctx,
                &tables,
                &mut gpu_usable,
                &pass,
                &mut sum,
                &mut half,
                &cancel,
            )
        });
        Live {
            notices: notices(run),
            ends,
            gpu_usable,
            sum,
            half,
        }
    })
}

/// Each live render reports the reason of its declined pass once and gives the
/// CPU result; a successful or cancelled pass is silent. Fails when the live caller's
/// notification is removed or forwards another reason.
#[test]
fn each_cached_live_render_reports_its_first_decline_once() {
    let cpu = live(false, &[]);
    assert_eq!(cpu.notices, [] as [&str; 0]);
    let traced = [PassEnd::Traced, PassEnd::Traced];
    assert_eq!(cpu.ends, traced);
    assert!(cpu.sum.iter().any(|pixel| *pixel != Vec3::ZERO));
    for reason in [FIRST, SECOND] {
        let declined = live(true, &[GpuAccumulate::Declined(reason)]);
        assert_eq!(declined.notices, [reason]);
        assert!(!declined.gpu_usable, "the render stays on the CPU");
        assert_eq!(declined.ends, traced);
        assert_eq!(declined.sum, cpu.sum, "the CPU result, byte for byte");
        assert_eq!(declined.half, cpu.half);
    }
    let done = live(true, &[GpuAccumulate::Done, GpuAccumulate::Done]);
    assert_eq!(done.notices, [] as [&str; 0]);
    assert!(done.gpu_usable);
    assert_eq!(done.ends, traced);
    let cancelled = live(true, &[GpuAccumulate::Cancelled, GpuAccumulate::Cancelled]);
    assert_eq!(cancelled.notices, [] as [&str; 0]);
    assert_eq!(cancelled.ends, [PassEnd::Cancelled, PassEnd::Cancelled]);
}
