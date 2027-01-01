//! Tests of the per-connection frame buffers (`ConnectionFrames`) and the live tile set a
//! connection keeps between two passes.

use super::*;

fn allocations(frames: &ConnectionFrames) -> usize {
    frames.allocations.load(Ordering::Relaxed)
}

/// Writes the live pixels of `buffers`, as a pass does.
fn write_live(buffers: &mut FrameBuffers, live: &LiveTiles, width: u32) {
    for tile in live.indices() {
        let (x0, y0, x1, y1) = live.tile_rect(*tile);
        for y in y0..y1 {
            for x in x0..x1 {
                let at = (y * width + x) as usize;
                buffers.sum[at] = Vec3::ONE;
                buffers.half_b[at] = Vec3::splat(2.0);
            }
        }
    }
}

/// A second pass on one connection reuses that connection's buffers (no new
/// allocation of two frames) and finds them all zero; only the live pixels of the last pass
/// were cleared, and they were the only ones written.
#[test]
fn a_second_pass_on_one_connection_reuses_its_frame_buffers_and_finds_them_zero() {
    let live = LiveTiles::from_indices(24, 16, 8, vec![1, 4]);
    let frames = ConnectionFrames::default();
    let mut first = frames.lease(24 * 16);
    assert_eq!(allocations(&frames), 1);
    write_live(&mut first, &live, 24);
    frames.give_back(first, &live, 24);
    let second = frames.lease(24 * 16);
    assert_eq!(
        allocations(&frames),
        1,
        "the pair was kept, not allocated again"
    );
    assert!(second.sum.iter().all(|v| *v == Vec3::ZERO));
    assert!(second.half_b.iter().all(|v| *v == Vec3::ZERO));
    // Another frame size is another pair.
    frames.give_back(second, &live, 24);
    let other = frames.lease(8 * 8);
    assert_eq!(allocations(&frames), 2);
    assert_eq!(other.sum.len(), 64);
    // Both live passes (plain and cached) take their buffers from the connection.
    for source in [include_str!("../live.rs"), include_str!("../live_cache.rs")] {
        assert!(source.contains("connection_frames.lease("));
        assert!(source.contains("connection_frames.give_back("));
    }
}

/// Two connections never share buffers, and a connection's buffers go with it: a
/// new connection starts with an allocation of its own, whatever an earlier one kept.
#[test]
fn two_connections_do_not_share_frame_buffers_and_the_buffers_go_with_the_connection() {
    let live = LiveTiles::from_indices(8, 8, 8, vec![0]);
    let one = ConnectionFrames::default();
    let kept = one.lease(64);
    one.give_back(kept, &live, 8);
    assert!(one.kept.lock().unwrap().is_some(), "the pair is kept");
    let two = ConnectionFrames::default();
    let _own = two.lease(64);
    assert_eq!(
        allocations(&two),
        1,
        "the second connection got no buffers of the first"
    );
    assert!(
        one.kept.lock().unwrap().is_some(),
        "and took none away from it"
    );
    drop(one);
    let three = ConnectionFrames::default();
    let _fresh = three.lease(64);
    assert_eq!(allocations(&three), 1, "nothing outlives its connection");
}

/// A request for `indices` of a 16 x 8 frame in 8-pixel tiles.
fn pass_request(indices: Vec<u32>) -> pleochroma_net::messages::LivePassRequest {
    let scene = crate::test_support::scene(16, 8);
    let live = LiveTiles::from_indices(scene.width, scene.height, 8, indices);
    pleochroma_net::messages::LivePassRequest {
        request_id: 1,
        scene,
        first_sample: 0,
        samples: 2,
        live: pleochroma_net::messages::LiveTileSet::from_live(&live),
    }
}

/// Two consecutive passes naming the same set decode it once and get equal tiles (the
/// clone that shares the GPU's pixel plan); a changed set decodes again, and a refused set
/// keeps nothing.
#[test]
fn a_connection_decodes_an_equal_live_tile_set_once_and_a_changed_set_again() {
    let frames = ConnectionFrames::default();
    let decodes = || frames.decodes.load(Ordering::Relaxed);
    let first = frames.live_tiles(&pass_request(vec![0])).unwrap();
    let second = frames.live_tiles(&pass_request(vec![0])).unwrap();
    assert_eq!(decodes(), 1, "the equal set was not decoded again");
    assert_eq!(first, second);
    let changed = frames.live_tiles(&pass_request(vec![1])).unwrap();
    assert_eq!(decodes(), 2, "a changed set is decoded");
    assert_ne!(changed, first);
    let mut none = pass_request(vec![1]);
    none.samples = 0;
    assert_eq!(
        frames.live_tiles(&none),
        Err(pleochroma_net::messages::LivePassError::NoSamples),
        "the sample check still runs on a kept set"
    );
    let mut bad = pass_request(vec![1]);
    bad.live.mask = vec![0];
    assert!(frames.live_tiles(&bad).is_err());
    assert_eq!(frames.live_tiles(&pass_request(vec![1])).unwrap(), changed);
    assert_eq!(decodes(), 3, "the refused set decoded and kept nothing");
}
