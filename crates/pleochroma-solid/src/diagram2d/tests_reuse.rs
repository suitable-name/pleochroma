//! Regression tests of the per-frame work of the diagram: a reused frame, the end
//! view through the projection and the meet-point markers kept with the cache entry.

use super::{
    DiagramConfig, DiagramFrame, DiagramStyle, PanelKind,
    fill::meet_marker_points,
    render::{SingleView, Turn, render_single, turned_quarter},
    render_diagram_end_view_prepared, render_diagram_prepared, render_diagram_prepared_into,
    render_diagram_single_panel_prepared, render_diagram_single_panel_prepared_into,
};
use crate::mesh_cache::{CachedMesh, MARKER_RESOLVES, MeshCache};
use glam::Vec3;
use pleochroma::geometry::cuts::StandardGemCuts;
use std::cell::Cell;

fn with_rbc<R>(body: impl FnOnce(&CachedMesh) -> R) -> R {
    let planes: Vec<(Vec3, f32)> = StandardGemCuts::standard_round_brilliant()
        .into_iter()
        .map(|plane| (Vec3::from(plane.normal), -plane.d))
        .collect();
    let mut cache = MeshCache::default();
    let cached = cache.get_or_build(&planes).expect("RBC-445 must close");
    body(cached)
}

fn config(width: u32, height: u32) -> DiagramConfig {
    DiagramConfig {
        width,
        height,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 8,
        mirror: true,
    }
}

/// A style with highlights, a flagged facet and labels, so every buffer of the frame is
/// written.
fn busy_style(facet_count: usize) -> DiagramStyle {
    DiagramStyle {
        flagged: (0..facet_count).map(|id| id % 6 == 0).collect(),
        selected: (0..facet_count).map(|id| id % 5 == 0).collect(),
        hovered: Some(3),
        selected_facet: Some(10),
        multi_selected: vec![1, 4, 9],
        moved: vec![2, 6, 12],
        facet_labels: vec!["12".to_string(); facet_count],
        ..DiagramStyle::default()
    }
}

/// Every buffer of both frames is equal.
fn assert_frames_equal(left: &DiagramFrame, right: &DiagramFrame, what: &str) {
    assert_eq!(
        (left.width(), left.height()),
        (right.width(), right.height()),
        "{what}"
    );
    assert_eq!(left.color(), right.color(), "{what}: color");
    assert_eq!(left.pick(), right.pick(), "{what}: pick");
    assert_eq!(left.tooth(), right.tooth(), "{what}: tooth");
    assert_eq!(left.depth, right.depth, "{what}: depth");
    assert_eq!(left.layout, right.layout, "{what}: layout");
}

/// A frame drawn into a reused `DiagramFrame` equals a frame drawn into a blank one, after
/// a larger and after a smaller frame, for the three-panel and the single-panel draw.
#[test]
fn a_reused_frame_equals_a_blank_one_after_a_larger_and_a_smaller_frame() {
    with_rbc(|cached| {
        let style = busy_style(cached.facet_centroids.len());
        let mut reused = DiagramFrame::blank(1, 1, style.background);
        for (width, height) in [(420, 300), (150, 100), (300, 210), (90, 60)] {
            let config = config(width, height);
            render_diagram_prepared_into(&mut reused, cached, &config, &style)
                .expect("a small frame");
            let fresh = render_diagram_prepared(cached, &config, &style);
            assert_frames_equal(&reused, &fresh, &format!("{width}x{height}"));
            render_diagram_single_panel_prepared_into(
                &mut reused,
                cached,
                &config,
                &style,
                PanelKind::Pavilion,
            )
            .expect("a small frame");
            let single =
                render_diagram_single_panel_prepared(cached, &config, &style, PanelKind::Pavilion);
            assert_frames_equal(&reused, &single, &format!("single {width}x{height}"));
        }
    });
}

/// The reset of a frame that lost its color (`take_color`) is a full blank frame again.
#[test]
fn a_reset_frame_is_a_blank_frame_whatever_it_held() {
    let background = [12, 14, 20, 255];
    let mut frame = DiagramFrame::blank(40, 30, [1, 2, 3, 4]);
    let _ = frame.take_color();
    frame.reset(25, 18, background).expect("a small frame");
    let blank = DiagramFrame::blank(25, 18, background);
    assert_frames_equal(&frame, &blank, "after take_color");
}

/// A frame over the pixel limit is reported by `reset` and by the `_into` draws, and left as
/// the empty `0 x 0` frame, never allocated; the frame is usable again at a good size.
///
/// Fails when the refusal is swallowed (`Ok`), or when the oversize frame keeps its old size.
#[test]
fn a_frame_over_the_limit_is_reported_and_left_empty() {
    let background = [12, 14, 20, 255];
    let too_big = crate::raster::FrameSizeError {
        width: u32::MAX,
        height: u32::MAX,
    };
    let mut frame = DiagramFrame::blank(40, 30, background);
    assert_eq!(frame.reset(u32::MAX, u32::MAX, background), Err(too_big));
    assert_eq!((frame.width(), frame.height()), (0, 0));
    assert_eq!(frame.color().len(), 0);
    with_rbc(|cached| {
        let style = DiagramStyle::default();
        let mut frame = DiagramFrame::blank(40, 30, background);
        let oversize = config(u32::MAX, u32::MAX);
        assert_eq!(
            render_diagram_prepared_into(&mut frame, cached, &oversize, &style),
            Err(too_big)
        );
        assert_eq!((frame.width(), frame.height()), (0, 0));
        assert_eq!(
            render_diagram_single_panel_prepared_into(
                &mut frame,
                cached,
                &oversize,
                &style,
                PanelKind::Crown,
            ),
            Err(too_big)
        );
        render_diagram_prepared_into(&mut frame, cached, &config(60, 40), &style)
            .expect("a small frame again");
        assert_eq!((frame.width(), frame.height()), (60, 40));
    });
}

/// A second diagram draw into the same frame allocates none of the working vectors: the
/// address and capacity of every one is what the first draw left, in the three-panel and the
/// single-panel draw. Fails when a draw makes its vectors afresh (`PanelScratch::new` per
/// frame): the addresses then change.
#[test]
fn a_second_draw_into_a_frame_allocates_no_panel_buffer() {
    with_rbc(|cached| {
        let style = busy_style(cached.facet_centroids.len());
        let config = config(420, 300);
        let mut frame = DiagramFrame::default();
        render_diagram_prepared_into(&mut frame, cached, &config, &style).expect("a small frame");
        let grown = frame.buffers.identities();
        assert!(
            grown.iter().filter(|&&(_, capacity)| capacity > 0).count() >= 6,
            "the first draw grew the vectors it uses: {grown:?}"
        );
        render_diagram_prepared_into(&mut frame, cached, &config, &style).expect("a small frame");
        assert_eq!(
            frame.buffers.identities(),
            grown,
            "the second draw reuses them"
        );
        let single = |frame: &mut DiagramFrame| {
            render_diagram_single_panel_prepared_into(
                frame,
                cached,
                &config,
                &style,
                PanelKind::Crown,
            )
            .expect("a small frame");
        };
        single(&mut frame);
        let after_single = frame.buffers.identities();
        single(&mut frame);
        assert_eq!(
            frame.buffers.identities(),
            after_single,
            "and so does a single panel"
        );
    });
}

/// A frame that is drawn again keeps its pixel, pick, tooth and depth buffers: the address of
/// each is what the first draw left. This is what a caller that hands the whole frame back (and
/// copies the color out instead of taking it) relies on to allocate none of the 12 bytes per
/// pixel per frame. Fails when a draw or the reset makes any of the four afresh, or when the
/// color is taken out of the frame (`take_color` leaves it without a buffer).
#[test]
fn a_recycled_frame_keeps_its_pixel_pick_tooth_and_depth_buffers() {
    with_rbc(|cached| {
        let (style, config) = (busy_style(cached.facet_centroids.len()), config(420, 300));
        let mut frame = DiagramFrame::default();
        render_diagram_prepared_into(&mut frame, cached, &config, &style).expect("a small frame");
        let addresses = |frame: &DiagramFrame| {
            [
                frame.color.as_ptr().addr(),
                frame.pick.as_ptr().addr(),
                frame.tooth.as_ptr().addr(),
                frame.depth.as_ptr().addr(),
            ]
        };
        let first = addresses(&frame);
        assert!(first.iter().all(|&address| address != 0));
        let copied = frame.color().to_vec();
        assert_eq!(
            copied.len(),
            frame.color().len(),
            "copying leaves the frame whole"
        );
        render_diagram_prepared_into(&mut frame, cached, &config, &style).expect("a small frame");
        assert_eq!(addresses(&frame), first, "the second draw reuses all four");
        assert_eq!(
            frame.color(),
            copied.as_slice(),
            "and draws the same picture"
        );
    });
}

/// The end view through the projection equals the end view of the copied, turned mesh.
///
/// The reference draws `turned_quarter(mesh)`, the way the end view was drawn before the
/// turn moved into the projection: the same panel, caption and layout, no turn.
#[test]
fn the_end_view_through_the_projection_equals_the_end_view_of_the_turned_copy() {
    with_rbc(|cached| {
        let style = busy_style(cached.facet_centroids.len());
        let facet_count = cached.facet_centroids.len();
        let turned_copy = CachedMesh::build(turned_quarter(&cached.mesh), facet_count)
            .expect("a test mesh is tiny");
        for (width, height) in [(300, 400), (160, 120)] {
            let config = config(width, height);
            let reference = render_single(
                &turned_copy,
                &config,
                &style,
                &SingleView {
                    panel: PanelKind::Profile,
                    caption: "END",
                    turn: Turn::None,
                },
            )
            .expect("an allowed frame size");
            let projected = render_diagram_end_view_prepared(cached, &config, &style);
            assert_frames_equal(&projected, &reference, &format!("{width}x{height}"));
            // The end view is not the profile: the test would pass vacuously on a stone that
            // looks the same from both sides.
            let profile =
                render_diagram_single_panel_prepared(cached, &config, &style, PanelKind::Profile);
            assert_ne!(projected.pick(), profile.pick());
        }
    });
}

/// The marker points from the cache entry equal the per-frame result, are resolved once while
/// the pairs stay the same, and are resolved again for other pairs.
#[test]
fn the_marker_points_of_the_cache_entry_equal_the_per_frame_result() {
    with_rbc(|cached| {
        let facet_count = u32::try_from(cached.facet_centroids.len()).expect("small");
        let pair = (0..facet_count)
            .flat_map(|a| (a + 1..facet_count).map(move |b| (a, b)))
            .find(|&(a, b)| !meet_marker_points(&cached.mesh, &[(a, b)], 1e-4).is_empty())
            .expect("two facets of the stone meet");
        let other = (0..facet_count)
            .flat_map(|a| (a + 1..facet_count).map(move |b| (a, b)))
            .find(|&(a, b)| {
                (a, b) != pair && !meet_marker_points(&cached.mesh, &[(a, b)], 1e-4).is_empty()
            })
            .expect("another pair meets");

        let runs = Cell::new(0u32);
        let resolve = |pairs: &[(u32, u32)]| {
            cached.marker_points_with(pairs, || {
                runs.set(runs.get() + 1);
                meet_marker_points(&cached.mesh, pairs, 1e-4)
            })
        };
        let first = resolve(&[pair]);
        assert_eq!(
            &*first,
            meet_marker_points(&cached.mesh, &[pair], 1e-4).as_slice()
        );
        let again = resolve(&[pair]);
        assert_eq!(runs.get(), 1, "the same pairs are resolved once");
        assert_eq!(&*again, &*first);
        let changed = resolve(&[other]);
        assert_eq!(runs.get(), 2, "other pairs are resolved again");
        assert_eq!(
            &*changed,
            meet_marker_points(&cached.mesh, &[other], 1e-4).as_slice()
        );
        let _ = resolve(&[]);
        assert_eq!(runs.get(), 3);
    });
}

/// The diagram draw itself resolves the meet-point markers once per pair
/// list, through the cache entry: the production resolver counter rises by one on the first draw,
/// stays where it is on a second draw with the same pairs, and rises again for other pairs.
///
/// Fails when `marker_points_of` resolves the markers every frame or bypasses the cache entry.
#[test]
fn a_diagram_draw_resolves_the_markers_once_per_pair_list() {
    with_rbc(|cached| {
        let facet_count = u32::try_from(cached.facet_centroids.len()).expect("small");
        let meeting: Vec<(u32, u32)> = (0..facet_count)
            .flat_map(|a| (a + 1..facet_count).map(move |b| (a, b)))
            .filter(|&(a, b)| !meet_marker_points(&cached.mesh, &[(a, b)], 1e-4).is_empty())
            .take(2)
            .collect();
        assert_eq!(meeting.len(), 2, "two meeting pairs");
        let style_of = |pair| DiagramStyle {
            meet_marker_pairs: vec![pair],
            ..DiagramStyle::default()
        };
        let config = config(420, 300);
        let resolves = || MARKER_RESOLVES.get();
        let start = resolves();
        let first = style_of(meeting[0]);
        let _ = render_diagram_prepared(cached, &config, &first);
        assert_eq!(resolves(), start + 1, "the first draw resolves the markers");
        let _ = render_diagram_prepared(cached, &config, &first);
        assert_eq!(
            resolves(),
            start + 1,
            "the second draw reads the kept points"
        );
        let _ = render_diagram_prepared(cached, &config, &style_of(meeting[1]));
        assert_eq!(resolves(), start + 2, "other pairs are resolved again");
    });
}

/// Frames drawn from one cache entry twice (the second time from the kept markers) are equal,
/// and the markers are in them.
#[test]
fn frames_with_kept_marker_points_are_equal_and_show_the_markers() {
    with_rbc(|cached| {
        let facet_count = u32::try_from(cached.facet_centroids.len()).expect("small");
        let pair = (0..facet_count)
            .flat_map(|a| (a + 1..facet_count).map(move |b| (a, b)))
            .find(|&(a, b)| !meet_marker_points(&cached.mesh, &[(a, b)], 1e-4).is_empty())
            .expect("two facets of the stone meet");
        let style = DiagramStyle {
            meet_marker_pairs: vec![pair],
            ..DiagramStyle::default()
        };
        let config = config(420, 300);
        let first = render_diagram_prepared(cached, &config, &style);
        let second = render_diagram_prepared(cached, &config, &style);
        assert_frames_equal(&first, &second, "second draw");
        let marker = style.meet_marker_color;
        let (pixels, _) = first.color().as_chunks::<4>();
        let marker_pixels = pixels.iter().filter(|pixel| pixel[..3] == marker).count();
        assert!(marker_pixels > 0, "no meet marker is drawn");
    });
}
