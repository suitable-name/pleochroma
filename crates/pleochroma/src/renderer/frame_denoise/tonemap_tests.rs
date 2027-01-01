//! The split tone map of a denoised frame when the system refuses its helpers.

use super::tonemap_cancellable;
use glam::Vec3;
use std::sync::atomic::AtomicBool;

#[test]
fn a_refused_helper_changes_no_result() {
    let colors: Vec<Vec3> = (0..20_000)
        .map(|i| Vec3::splat(i as f32 / 20_000.0))
        .collect();
    let run = || {
        let mut rgba = vec![0_u8; colors.len() * 4];
        let complete = tonemap_cancellable(&colors, 4, &mut rgba, &AtomicBool::new(false));
        (complete, rgba)
    };
    let expected = run();
    let refused = crate::share_out::refuse_helpers(0);
    assert_eq!(run(), expected);
    assert_eq!(refused.refused(), 1);
}
