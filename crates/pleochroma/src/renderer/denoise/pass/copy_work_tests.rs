//! Worker coverage and cancellation in the denoiser's real input copy.

use super::*;
use crate::renderer::thread_audit::{Stage, WorkAudit};
use std::sync::Arc;

#[test]
fn denoise_input_copy_workers_cover_each_texel_once_at_the_split() {
    for (len, max_workers) in [
        (511 * 255, 1),
        (256 * 512, 2),
        (511 * 257, 2),
        (513 * 513, 4),
    ] {
        let colors: Vec<_> = (0..len).map(|i| Vec3::splat((i % 31) as f32)).collect();
        let mut dest = SharedColors::new();
        dest.resize(len);
        for threads in [1, 2, 4] {
            let (complete, audit) =
                WorkAudit::capture(Stage::DenoiseCopy, threads.min(max_workers), None, || {
                    dest.fill_from(&colors, threads, &AtomicBool::new(false))
                });
            assert!(complete);
            audit.assert_exact_partitions(len, 1);
            assert!(
                colors
                    .iter()
                    .enumerate()
                    .all(|(i, &color)| dest.load(i) == color)
            );
        }
    }
}

#[test]
fn cancelling_after_each_denoise_copy_worker_writes_rejects_the_input() {
    let len = 513 * 513;
    let colors = vec![Vec3::ONE; len];
    let mut dest = SharedColors::new();
    dest.resize(len);
    for workers in [1, 2, 4] {
        let cancel = Arc::new(AtomicBool::new(false));
        let (complete, audit) = WorkAudit::capture(
            Stage::DenoiseCopy,
            workers,
            Some(Arc::clone(&cancel)),
            || dest.fill_from(&colors, workers, &cancel),
        );
        assert!(!complete);
        audit.assert_exact_partitions(len, 1);
    }
}
