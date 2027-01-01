//! The pixels of a segmentation are sorted once per input, however many cluster counts run.

use super::{
    SuggestOptions,
    segment::{segment_views, sorts_run},
    tests_pipeline::two_colour_view,
};

/// Fails when the pixels are sorted for each cluster count
/// instead of once for the input (two counts run here, so two sorts).
#[test]
fn the_pixels_are_sorted_once_however_many_cluster_counts_are_run() {
    let view = two_colour_view();
    let before = sorts_run();
    let chosen = segment_views(std::slice::from_ref(&view), &SuggestOptions::default())
        .expect("a segmentation");
    assert_eq!(sorts_run() - before, 1);
    let tried: Vec<usize> = chosen.inertia.iter().map(|&(k, _)| k).collect();
    assert_eq!(tried, [1, 2], "both counts ran on the one sort");

    // Each count on the shared order gives what a fit of that count alone gives.
    for &(k, inertia) in &chosen.inertia {
        let alone = SuggestOptions {
            k: Some(k),
            ..SuggestOptions::default()
        };
        let before = sorts_run();
        let fit = segment_views(std::slice::from_ref(&view), &alone).expect("a segmentation");
        assert_eq!(sorts_run() - before, 1);
        assert_eq!(fit.inertia, [(k, inertia)]);
    }

    // Another input is sorted afresh.
    let mut changed = view;
    changed.values.reverse();
    let before = sorts_run();
    segment_views(&[changed], &SuggestOptions::default()).expect("a segmentation");
    assert_eq!(sorts_run() - before, 1);
}
