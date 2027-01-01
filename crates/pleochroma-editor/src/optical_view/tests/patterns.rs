use super::super::patterns::{
    CellGrid, HATCH_PERIOD, MAP_EDGE, MIN_MAP_HATCH_PERIOD, Paint, PatternStone, STATIC_BIT,
    VIEWER_BIT, beauty_coord, crown_entry, draw_map, flags_of, map_extent, map_hatch_period,
    on_hatch, pixel_color, to_byte, trace,
};
use glam::Vec3;
use pleochroma::{
    color::metrics::{CellState, PatternCell, PatternPose, PatternStack},
    geometry::plane::GpuFacetPlane,
    optics::{materials::GemMaterial, raytracer::Camera},
};

/// A box: `x` and `z` within 1, `y` within 0.5.
fn slab() -> Vec<GpuFacetPlane> {
    [
        (Vec3::Y, -0.5),
        (Vec3::NEG_Y, -0.5),
        (Vec3::X, -1.0),
        (Vec3::NEG_X, -1.0),
        (Vec3::Z, -1.0),
        (Vec3::NEG_Z, -1.0),
    ]
    .map(|(normal, offset)| GpuFacetPlane::try_new(normal, offset).expect("a valid slab face"))
    .to_vec()
}

#[test]
fn to_byte_rounds_and_saturates_at_the_edges() {
    assert_eq!(to_byte(0.0), 0);
    assert_eq!(to_byte(127.4), 127);
    assert_eq!(to_byte(127.6), 128);
    assert_eq!(to_byte(255.0), 255);
    assert_eq!(to_byte(f32::NAN), 0);
    assert_eq!(to_byte(-3.0), 0);
    assert_eq!(to_byte(f32::NEG_INFINITY), 0);
    assert_eq!(to_byte(300.0), 255);
    assert_eq!(to_byte(f32::INFINITY), 255);
}

fn cell(state: CellState) -> PatternCell {
    PatternCell {
        state,
        zone: [0.0; 3],
        exit: None,
        path: None,
    }
}

/// A 2 by 2 stack on the stone, one column of states per pose.
fn stack(poses: &[[CellState; 4]]) -> PatternStack {
    PatternStack {
        grid: 2,
        region: vec![1; 4],
        poses: poses
            .iter()
            .map(|states| PatternPose {
                cells: states.iter().copied().map(cell).collect(),
            })
            .collect(),
    }
}

fn paint(static_layer: bool, viewer_layer: bool) -> Paint {
    Paint {
        static_layer,
        viewer_layer,
        high_contrast: false,
        opacity: 0.5,
    }
}

#[test]
fn a_ray_from_above_enters_through_the_table() {
    let planes = slab();
    let entry = crown_entry(&planes, Vec3::new(0.2, 5.0, 0.3), Vec3::NEG_Y).unwrap();
    assert!(entry.abs_diff_eq(Vec3::new(0.2, 0.5, 0.3), 1e-5), "{entry}");
}

#[test]
fn a_ray_from_below_a_side_or_a_miss_has_no_crown_entry() {
    let planes = slab();
    assert!(crown_entry(&planes, Vec3::new(0.2, -5.0, 0.3), Vec3::Y).is_none());
    assert!(crown_entry(&planes, Vec3::new(5.0, 0.0, 0.0), Vec3::NEG_X).is_none());
    assert!(crown_entry(&planes, Vec3::new(3.0, 5.0, 0.0), Vec3::NEG_Y).is_none());
    assert!(crown_entry(&planes, Vec3::new(0.0, 0.0, 0.0), Vec3::NEG_Y).is_none());
}

#[test]
fn the_flags_follow_the_layer_rules_of_the_overlay() {
    use CellState::{Lit, Observer, Unlit};
    let flags = flags_of(&stack(&[
        [Observer, Lit, Lit, Unlit],
        [Unlit, Lit, Unlit, Unlit],
    ]));
    assert_eq!(
        flags[0],
        STATIC_BIT | VIEWER_BIT,
        "unlit in both, observer first"
    );
    assert_eq!(flags[1], STATIC_BIT, "lit in both");
    assert_eq!(flags[2], 0, "lit, then unlit");
    assert_eq!(flags[3], STATIC_BIT, "unlit in both");
}

#[test]
fn the_viewer_fill_wins_and_the_static_layer_is_hatched() {
    let both = STATIC_BIT | VIEWER_BIT;
    assert_eq!(
        pixel_color(both, [1, 1], HATCH_PERIOD, &paint(true, true)),
        Some([0, 166, 255, 128])
    );
    assert_eq!(
        pixel_color(STATIC_BIT, [2, 1], HATCH_PERIOD, &paint(true, true)),
        None
    );
    assert_eq!(
        pixel_color(STATIC_BIT, [6, 0], HATCH_PERIOD, &paint(true, false)),
        Some([217, 77, 191, 128])
    );
    assert_eq!(
        pixel_color(VIEWER_BIT, [6, 0], HATCH_PERIOD, &paint(true, false)),
        None
    );
    assert_eq!(
        pixel_color(both, [6, 0], HATCH_PERIOD, &paint(false, false)),
        None
    );
}

/// A map reduced 6 times from the frame keeps gaps between its hatch lines: beauty coordinates
/// are all multiples of 6, so a hatch sampled there would be solid.
#[test]
fn the_hatch_keeps_gaps_when_the_map_is_reduced_six_times() {
    let (frame, map) = (1920, 320);
    let period = map_hatch_period(frame, map);
    assert!(period >= MIN_MAP_HATCH_PERIOD);
    let row: Vec<bool> = (0..map).map(|x| on_hatch(x, 5, period)).collect();
    assert!(row.iter().any(|&on| on), "there are lines");
    assert!(row.iter().any(|&on| !on), "and gaps between them");
    // Unreduced, the period is the beauty period.
    assert_eq!(map_hatch_period(640, 640), HATCH_PERIOD);
    // Through the drawing path: a fully static map is neither empty nor solid.
    let planes = slab();
    let stack = stack(&[[CellState::Unlit; 4]]);
    let flags = flags_of(&stack);
    let grid = CellGrid {
        stack: &stack,
        half_extent: 1.0,
        half_cell_shift: false,
    };
    let above = Camera::new(0.0, 1.2, 5.0, 40.0).expect("a fixed pose is a valid camera");
    let big = [MAP_EDGE * 6, MAP_EDGE * 6 / 2];
    let map = draw_map(&planes, &grid, &flags, &above, big, &paint(true, false)).unwrap();
    let stone: Vec<bool> = map
        .bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3] != 0)
        .collect();
    let hatched = stone.iter().filter(|&&on| on).count();
    let in_stone_row = (map.width as usize) * (map.height as usize / 2);
    assert!(hatched > 0, "the static hatch is drawn");
    let middle = &stone[in_stone_row..in_stone_row + map.width as usize];
    let first = middle.iter().position(|&on| on).expect("a line in the row");
    let last = middle
        .iter()
        .rposition(|&on| on)
        .expect("a line in the row");
    assert!(
        middle[first..=last].iter().any(|&on| !on),
        "between the first and the last line of the stone there are gaps"
    );
}

#[test]
fn the_map_is_drawn_for_a_camera_above_and_empty_from_below() {
    let planes = slab();
    let stack = stack(&[[CellState::Observer; 4]]);
    let flags = flags_of(&stack);
    let grid = CellGrid {
        stack: &stack,
        half_extent: 1.0,
        half_cell_shift: false,
    };
    let above = Camera::new(0.0, 1.2, 5.0, 40.0).expect("a fixed pose is a valid camera");
    let map = draw_map(
        &planes,
        &grid,
        &flags,
        &above,
        [64, 48],
        &paint(false, true),
    )
    .unwrap();
    assert_eq!([map.width, map.height], [64, 48]);
    let at = |x: usize, y: usize| &map.bytes[(y * 64 + x) * 4..(y * 64 + x) * 4 + 4];
    assert_eq!(at(32, 24), [0, 166, 255, 128], "the table is marked");
    assert_eq!(at(1, 1)[3], 0, "off the stone stays clear");
    let below = Camera::new(0.0, -1.2, 5.0, 40.0).expect("a fixed pose is a valid camera");
    let none = draw_map(
        &planes,
        &grid,
        &flags,
        &below,
        [64, 48],
        &paint(false, true),
    )
    .unwrap();
    assert!(
        none.bytes.iter().all(|&byte| byte == 0),
        "nothing from below"
    );
    assert!(draw_map(&planes, &grid, &flags, &above, [0, 48], &paint(false, true)).is_none());
}

#[test]
fn the_map_extent_keeps_the_aspect_and_never_grows_the_frame() {
    assert_eq!(map_extent([1600, 800]), [320, 160]);
    assert_eq!(map_extent([100, 80]), [100, 80]);
    assert_eq!(map_extent([1, 5000]), [1, 320]);
}

/// A map pixel's centre is mapped into the beauty frame the map is laid over.
#[test]
fn beauty_coord_maps_map_pixels_into_the_beauty_frame() {
    assert_eq!(beauty_coord([0, 0], [64, 48], [64, 48]), [0.5, 0.5]);
    assert_eq!(beauty_coord([1, 2], [128, 96], [64, 48]), [3.0, 5.0]);
    // A zero map extent is read as one, so the map pixel covers half the frame per step.
    assert_eq!(beauty_coord([0, 0], [3, 3], [0, 0]), [1.5, 1.5]);
}

/// A cancelled trace gives no stack.
#[test]
fn a_cancelled_trace_gives_no_stack() {
    let session = crate::EditorSession::from_template(crate::guide::lesson_start_spec(5), 5);
    let design = &session.design;
    let solved = design.solve().expect("every template solves");
    let planes = crate::solve_policy::design_to_gpu_planes_from_solved(design, &solved);
    let material = GemMaterial::diamond();
    let stone = PatternStone {
        planes: &planes,
        tools: &[],
        finishes: &[],
        material: &material,
    };
    assert_eq!(
        trace(&stone, || true).err(),
        Some(crate::trials::NoPattern::Cancelled),
        "cancelled before tracing"
    );
}
