//! Exact-value tests of the Solid raster. Each one fails when the rule it is
//! named for breaks, not merely when "some pixel differs".
//!
//! The expected pixels do not come from the code under test: they come from an independent ray
//! cast of the box (`Camera::generate_ray` against the six planes, in `f64`), from the
//! rasterizer's own edge pixels (told apart by re-rendering with another edge color, never by
//! comparing a pixel with the edge color a fill might share) and from the documented formulas.

use super::{tests::unit_box_mesh, *};
use crate::{
    mesh_cache::CachedMesh,
    text::{TextRole, Typesetter, box_at, centred_pen},
};
use glam::DVec3;
use pleochroma::{geometry::stone_metrics::SolidMesh, optics::raytracer::Camera};

/// A small frame dimension or pixel coordinate as `f32`.
pub(super) fn fl(value: u32) -> f32 {
    f32::from(u16::try_from(value).expect("a test frame is far below 65536 px"))
}

/// The default style without the orientation marker, so only the stone is drawn.
pub(super) fn no_marker() -> SolidStyle {
    SolidStyle {
        show_orientation_marker: false,
        ..SolidStyle::default()
    }
}

/// The half extents of the box of [`unit_box_mesh`].
const BOX_HALF: [f64; 3] = [1.0, 0.6, 1.0];

/// The facet (`+X, -X, +Y, -Y, +Z, -Z` = `0..=5`) and the ray parameter where the ray
/// `origin + t * dir` first enters the unit box, `None` for a miss. A slab test, written
/// here and not taken from the rasterizer.
fn first_box_hit(origin: DVec3, dir: DVec3) -> Option<(u32, f64)> {
    let (mut enter, mut leave, mut facet) = (f64::NEG_INFINITY, f64::INFINITY, 0_u32);
    let (starts, steps) = (origin.to_array(), dir.to_array());
    for (axis, ((&half, &start), &step)) in BOX_HALF.iter().zip(&starts).zip(&steps).enumerate() {
        if step.abs() < 1e-12 {
            if start.abs() > half {
                return None;
            }
            continue;
        }
        let (t_neg, t_pos) = ((-half - start) / step, (half - start) / step);
        // The ray comes in through the face on the side it starts from.
        let (near, far, id) = if step > 0.0 {
            (t_neg, t_pos, 2 * axis + 1)
        } else {
            (t_pos, t_neg, 2 * axis)
        };
        if near > enter {
            enter = near;
            facet = u32::try_from(id).expect("a box facet id");
        }
        leave = leave.min(far);
    }
    (enter <= leave && enter > 0.0).then_some((facet, enter))
}

/// The ray-cast verdict of one pixel.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cell {
    /// Bit `f` set: a sample inside the pixel hit facet `f` first.
    pub seen: u8,
    /// Some sample inside the pixel missed the box.
    pub missed: bool,
    /// The view-space depth of the pixel-centre ray's hit, `NAN` for a miss.
    pub depth: f64,
}

impl Cell {
    /// The one facet every sample of the pixel hits, `None` when they disagree or miss.
    pub(super) fn certain_facet(self) -> Option<u32> {
        (!self.missed && self.seen.is_power_of_two()).then(|| self.seen.trailing_zeros())
    }

    /// Whether every sample of the pixel misses the box.
    pub(super) const fn certain_miss(self) -> bool {
        self.seen == 0
    }
}

/// The ray-cast verdicts of a whole frame, row-major.
pub(super) struct CastGrid {
    pub width: u32,
    pub height: u32,
    pub cells: Vec<Cell>,
}

/// How far from the pixel centre, in pixels, the four extra samples of a pixel lie. A pixel
/// whose five samples agree is further than this from every facet boundary.
const SAMPLE_OFFSET: f32 = 0.02;

/// Casts five rays per pixel of a `width x height` frame (the centre and four offsets) with
/// `Camera::generate_ray` and records what each hits on the unit box.
pub(super) fn cast_grid(camera: &Camera, width: u32, height: u32) -> CastGrid {
    let (w, h) = (fl(width), fl(height));
    let offsets = [
        (0.0, 0.0),
        (SAMPLE_OFFSET, 0.0),
        (-SAMPLE_OFFSET, 0.0),
        (0.0, SAMPLE_OFFSET),
        (0.0, -SAMPLE_OFFSET),
    ];
    let mut cells = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let mut cell = Cell {
                seen: 0,
                missed: false,
                depth: f64::NAN,
            };
            for (index, (dx, dy)) in offsets.into_iter().enumerate() {
                let ray = camera.generate_ray(fl(x) + dx, fl(y) + dy, w, h, 0.0, 0.0);
                let (origin, dir) = (ray.origin.as_dvec3(), ray.dir.as_dvec3());
                if let Some((facet, t)) = first_box_hit(origin, dir) {
                    cell.seen |= 1_u8 << facet;
                    if index == 0 {
                        cell.depth = t * dir.dot(camera.forward.as_dvec3());
                    }
                } else {
                    cell.missed = true;
                }
            }
            cells.push(cell);
        }
    }
    CastGrid {
        width,
        height,
        cells,
    }
}

/// The relative depth tolerance, `160` roundings of `f32`.
///
/// A row of up to 128 pixels (the widest test frame is 97) adds one rounding per step of the
/// affine `1 / a`; the plane fit, its cancellation and the ray cast add up to 32 more, each at
/// most `f32::EPSILON` relative.
fn depth_tolerance() -> f64 {
    160.0 * f64::from(f32::EPSILON)
}

/// Asserts that `raster` agrees with the ray cast `grid` on every pixel.
///
/// A pixel whose rays all hit one facet carries that facet and the analytic depth, a pixel
/// whose rays all miss is background, and a pixel in between is painted only with a facet one
/// of its rays hit (and is not background unless one of its rays missed). Returns the number
/// of certain facet pixels and of mixed pixels.
pub(super) fn assert_matches_cast(raster: &SolidRasterizer, grid: &CastGrid) -> (usize, usize) {
    assert_eq!((raster.width(), raster.height()), (grid.width, grid.height));
    let (mut certain, mut mixed) = (0, 0);
    for (index, ((cell, &tag), &depth)) in grid
        .cells
        .iter()
        .zip(raster.pick())
        .zip(raster.depth())
        .enumerate()
    {
        if let Some(facet) = cell.certain_facet() {
            certain += 1;
            assert_eq!(tag, facet + 1, "pixel {index}: the facet the rays hit");
            let error = (f64::from(depth) - cell.depth).abs();
            assert!(
                error <= cell.depth * depth_tolerance(),
                "pixel {index}: depth {depth} against the analytic {}",
                cell.depth
            );
        } else if cell.certain_miss() {
            assert_eq!(tag, 0, "pixel {index}: every ray misses");
        } else {
            mixed += 1;
            match tag.checked_sub(1) {
                Some(facet) => assert!(
                    cell.seen
                        .checked_shr(facet)
                        .is_some_and(|bits| bits & 1 == 1),
                    "pixel {index}: facet {facet} is none of the facets its rays hit"
                ),
                None => assert!(cell.missed, "pixel {index}: unpainted but every ray hits"),
            }
        }
    }
    (certain, mixed)
}

/// The pixels of `mesh` the rasterizer draws as edge, as a row-major mask.
///
/// These are the pixels that change when only `style.edge_color` changes. They are decided from
/// the rasterizer's own drawing, never by comparing a pixel with the edge color, so a fill
/// equal to the edge color cannot confuse it. Only the ordinary edge pass is told apart: the
/// highlight passes have their own colors.
pub(super) fn edge_mask(
    mesh: &SolidMesh,
    camera: &Camera,
    (width, height): (u32, u32),
    style: &SolidStyle,
) -> Vec<bool> {
    let render = |edge_color: [u8; 3]| {
        let mut raster = SolidRasterizer::new(width, height);
        raster.render(
            mesh,
            camera,
            &SolidStyle {
                edge_color,
                ..style.clone()
            },
        );
        raster
    };
    let (first, second) = (render([1, 2, 3]), render([250, 251, 252]));
    let (first, _) = first.color().as_chunks::<4>();
    let (second, _) = second.color().as_chunks::<4>();
    first.iter().zip(second).map(|(a, b)| a != b).collect()
}

/// A render of the unit box from `camera` in a `size x size` frame.
fn render_box(camera: &Camera, size: u32, style: &SolidStyle) -> SolidRasterizer {
    let mut raster = SolidRasterizer::new(size, size);
    raster.render(&unit_box_mesh(), camera, style);
    raster
}

/// The RGBA of pixel `index` of `raster`.
fn rgba(raster: &SolidRasterizer, index: usize) -> [u8; 4] {
    let (pixels, _) = raster.color().as_chunks::<4>();
    pixels[index]
}

/// The box seen from `+Z`: the near face, `(across, up)` pixels wide and high. The face is
/// parallel to the image plane at depth 4, so one pixel is `2 * fov_tan * 4 / height` world
/// units there.
fn front_face_pixels(camera: &Camera, size: u32) -> (f64, f64) {
    let pixel = 2.0 * f64::from(camera.fov_tan) * 4.0 / f64::from(size);
    (2.0 / pixel, 1.2 / pixel)
}

/// The box from `+Z` paints exactly the `+Z` facet where an independent ray cast says it is,
/// with the analytic depth, and the painted count is the face's area.
///
/// Fails when the fill misses or adds a pixel of the facet, takes the wrong facet id, paints
/// another facet, or when the depth plane or the pixel convention (a half pixel shift moves
/// the boundary pixels) is wrong.
#[test]
fn unit_cube_renders_expected_coverage_and_depth_ordering() {
    let camera = Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let raster = render_box(&camera, 64, &SolidStyle::default());
    let grid = cast_grid(&camera, 64, 64);
    let (certain, mixed) = assert_matches_cast(&raster, &grid);
    let painted = raster.pick().iter().filter(|&&tag| tag != 0).count();
    assert!(
        raster.pick().iter().all(|&tag| tag == 0 || tag == 5),
        "only +Z faces the camera"
    );
    assert!(
        (certain..=certain + mixed).contains(&painted),
        "{painted} painted, {certain} certain and {mixed} mixed pixels"
    );
    let (across, up) = front_face_pixels(&camera, 64);
    let painted_count = f64::from(u32::try_from(painted).expect("small"));
    let area_error = across.mul_add(up, -painted_count).abs();
    assert!(
        area_error <= 2.0 * (across + up),
        "{painted} painted against {across} x {up} expected"
    );
    assert_eq!(
        raster.pick_at(32, 32),
        Some(4),
        "the centre shows the +Z facet"
    );
    assert_eq!(
        raster.pick_at(0, 0),
        None,
        "the corner is outside the silhouette"
    );
}

/// `project` and `project_point` invert `Camera::generate_ray` to the rounding of `f32`.
///
/// Several poses, pans, frame shapes and distances are tried. The tolerance: a screen coordinate is `scale * b / a` with `scale = height / (2 fov_tan)`;
/// the point `origin + dir * along` and its view-space offset cost about 8 roundings of
/// `f32::EPSILON` relative to `|origin| + along`, which divided by the depth `a ~ along` is the
/// error of the ratio. Fails when the pixel convention shifts by a fraction of a pixel, the
/// frame width and height are swapped, the pan is dropped, or the depth is not the distance along
/// the view axis.
#[test]
fn project_and_project_point_agree_with_the_cameras_own_rays() {
    const OPS: f32 = 8.0;
    let cameras = [
        Camera::new(0.5, 0.3, 4.0, 42.0).expect("a fixed pose is a valid camera"),
        Camera::new(-2.0, -0.7, 2.5, 42.0)
            .expect("a fixed pose is a valid camera")
            .with_roll(0.4),
        Camera::new(0.3, 0.2, 5.0, 42.0)
            .expect("a fixed pose is a valid camera")
            .with_pan([0.2, -0.1]),
    ];
    for camera in &cameras {
        for (width, height) in [(128_u32, 96_u32), (90, 240)] {
            let (w, h) = (fl(width), fl(height));
            let scale = h / (2.0 * camera.fov_tan);
            for (px, py) in [(0.5, 0.5), (w / 2.0, h / 2.0), (w - 1.5, 3.25)] {
                let ray = camera.generate_ray(px, py, w, h, 0.0, 0.0);
                for along in [1.0_f32, 3.0, 40.0] {
                    let point = ray.origin + ray.dir * along;
                    let tolerance =
                        scale * OPS * f32::EPSILON * (camera.origin.length() + along) / along;
                    let (x, y, depth) =
                        project_point(camera, point, width, height).expect("in front");
                    assert!(
                        (x - px).abs() <= tolerance && (y - py).abs() <= tolerance,
                        "pixel ({px}, {py}) came back as ({x}, {y}) at {along}, tolerance {tolerance}"
                    );
                    let expected_depth = along * ray.dir.dot(camera.forward);
                    let depth_tolerance = OPS * f32::EPSILON * (camera.origin.length() + along);
                    assert!((depth - expected_depth).abs() <= depth_tolerance);
                    let wide = project(camera, point.as_dvec3(), w, h).expect("in front");
                    assert_eq!(
                        wide.0.to_bits(),
                        x.to_bits(),
                        "project is what project_point wraps"
                    );
                    assert!(depth > NEAR_EPS);
                }
            }
        }
        // Nothing projects from a frame with no area, from behind, or from the camera plane.
        let ahead = camera.origin + camera.forward * 2.0;
        assert!(project_point(camera, ahead, 0, 64).is_none());
        assert!(project_point(camera, ahead, 64, 0).is_none());
        assert!(project_point(camera, camera.origin - camera.forward, 64, 64).is_none());
        assert!(project_point(camera, camera.origin, 64, 64).is_none());
        let past_the_epsilon = camera.origin + camera.forward * (2.0 * NEAR_EPS);
        assert!(project_point(camera, past_the_epsilon, 64, 64).is_some());
        let inside_the_epsilon = camera.origin + camera.forward * (0.5 * NEAR_EPS);
        assert!(project_point(camera, inside_the_epsilon, 64, 64).is_none());
    }
}

/// Whether the `(2 * radius + 1)` square around `(x, y)` is certainly facet `facet` in `grid`.
fn certainly_inside(grid: &CastGrid, (x, y): (u32, u32), radius: u32, facet: u32) -> bool {
    let (lo_x, hi_x) = (x.checked_sub(radius), x + radius);
    let (lo_y, hi_y) = (y.checked_sub(radius), y + radius);
    let (Some(lo_x), Some(lo_y)) = (lo_x, lo_y) else {
        return false;
    };
    if hi_x >= grid.width || hi_y >= grid.height {
        return false;
    }
    (lo_y..=hi_y).all(|row| {
        (lo_x..=hi_x).all(|column| {
            let index = usize::try_from(row * grid.width + column).expect("small");
            grid.cells[index].certain_facet() == Some(facet)
        })
    })
}

/// A selected facet's interior is the fill blended 58% toward the selected color.
///
/// That holds on every pixel the ray cast puts well inside the facet, and the outline has its
/// own color.
///
/// Fails when the tint is dropped, changes strength, spills onto the neighbours, or when the
/// interior differs only by its edge pixels (the old assert was satisfied by the edge
/// color alone).
#[test]
fn selected_facets_get_a_visible_tint_and_the_selected_edge_color() {
    let camera = Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let mut selected = vec![false; 6];
    selected[4] = true;
    let style = SolidStyle {
        selected,
        selected_color: [0, 0, 255],
        edge_color: [10, 10, 10],
        ..no_marker()
    };
    let plain = render_box(&camera, 64, &no_marker());
    let tinted = render_box(&camera, 64, &style);
    let grid = cast_grid(&camera, 64, 64);
    let mut interior = 0_u32;
    for y in 0..64 {
        for x in 0..64 {
            if !certainly_inside(&grid, (x, y), 3, 4) {
                continue;
            }
            interior += 1;
            let index = usize::try_from(y * 64 + x).expect("small");
            let before = rgba(&plain, index);
            let expected = blend_toward([before[0], before[1], before[2]], [0, 0, 255], 0.58);
            assert_eq!(
                rgba(&tinted, index),
                [expected[0], expected[1], expected[2], 255],
                "({x}, {y})"
            );
            assert_ne!(rgba(&tinted, index), before, "({x}, {y}) is tinted");
        }
    }
    let (across, up) = front_face_pixels(&camera, 64);
    let expected_interior = (across - 6.0) * (up - 6.0);
    assert!(
        (f64::from(interior) - expected_interior).abs() <= 2.0 * (across + up),
        "{interior} interior pixels against {expected_interior}"
    );
    assert!(
        tinted
            .color()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[..3] == [0, 0, 255]),
        "the selected outline is drawn in the selected color"
    );
}

/// A flagged facet is hatched on exactly the stripe pixels `(x + y) % 12 < 6` of its own
/// non-edge pixels, in the hatch color, and nowhere else.
///
/// Fails when the stripe period or phase changes, the hatch reaches another facet, the
/// background or an edge pixel, or the hatch color is not used.
#[test]
fn flagged_facets_are_visibly_hatched() {
    let camera = Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let mut flagged = vec![false; 6];
    flagged[4] = true;
    let plain = render_box(&camera, 64, &no_marker());
    let hatched = render_box(
        &camera,
        64,
        &SolidStyle {
            flagged,
            ..no_marker()
        },
    );
    let edges = edge_mask(&unit_box_mesh(), &camera, (64, 64), &no_marker());
    assert_eq!(plain.pick(), hatched.pick(), "hatching changes no coverage");
    let hatch_color = no_marker().hatch_color;
    let hatch = [hatch_color[0], hatch_color[1], hatch_color[2], 255];
    let mut expected = plain.color().to_vec();
    let (mut stripes, mut face) = (0_usize, 0_usize);
    for (index, &tag) in plain.pick().iter().enumerate() {
        if tag != 5 || edges[index] {
            continue;
        }
        face += 1;
        if (index % 64 + index / 64) % 12 < 6 {
            stripes += 1;
            expected[index * 4..index * 4 + 4].copy_from_slice(&hatch);
        }
    }
    assert_eq!(hatched.color(), expected.as_slice());
    assert!(face > 100, "the facet's interior is {face} px");
    assert!(
        stripes * 4 >= face && stripes * 4 <= face * 3,
        "{stripes} of {face} pixels are stripes: about half"
    );
}

/// A tinted preform facet is the shade blended half toward the preform tint.
///
/// That holds on every non-edge pixel of the facet; edges and background are unchanged, and
/// with the tint off the picture is the ordinary one.
///
/// Fails when the tint is dropped, changes strength, reaches the edges or the background, or
/// stays on when `tint_preform` is off.
#[test]
fn preform_facets_are_tinted_and_never_hidden() {
    let camera = Camera::new(0.0, 0.0, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let plain = render_box(&camera, 64, &no_marker());
    let tint_color = no_marker().preform_tint_color;
    let tinted = render_box(
        &camera,
        64,
        &SolidStyle {
            preform_facets: vec![true; 5],
            ..no_marker()
        },
    );
    assert_eq!(
        tinted.pick_at(32, 32),
        Some(4),
        "a shown preform facet is still drawn and picked"
    );
    let edges = edge_mask(&unit_box_mesh(), &camera, (64, 64), &no_marker());
    let mut expected = plain.color().to_vec();
    let mut face = 0_usize;
    for (index, &tag) in plain.pick().iter().enumerate() {
        if tag != 5 || edges[index] {
            continue;
        }
        face += 1;
        let before = rgba(&plain, index);
        let blended = blend_toward([before[0], before[1], before[2]], tint_color, 0.5);
        expected[index * 4..index * 4 + 4]
            .copy_from_slice(&[blended[0], blended[1], blended[2], 255]);
    }
    assert!(face > 100, "the facet's interior is {face} px");
    assert_eq!(tinted.color(), expected.as_slice());
    assert_ne!(plain.color(), tinted.color());

    // Switching the tint off never opens the stone.
    let untinted = render_box(
        &camera,
        64,
        &SolidStyle {
            preform_facets: vec![true; 5],
            tint_preform: false,
            ..no_marker()
        },
    );
    assert_eq!(
        untinted.pick_at(32, 32),
        Some(4),
        "the stone is always closed"
    );
    assert_eq!(
        plain.color(),
        untinted.color(),
        "with the tint off a preform facet is ordinary"
    );
    assert_eq!(plain.pick(), untinted.pick());
}

/// The distance from `point` to the segment `from -> to`.
fn distance_to_segment(point: (f32, f32), from: (f32, f32), to: (f32, f32)) -> f32 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length_squared = dx.mul_add(dx, dy * dy);
    let along = if length_squared > 0.0 {
        ((point.0 - from.0).mul_add(dx, (point.1 - from.1) * dy) / length_squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let nearest = (along.mul_add(dx, from.0), along.mul_add(dy, from.1));
    (point.0 - nearest.0).hypot(point.1 - nearest.1)
}

/// The marker adds exactly three things to the picture, all in the marker color.
///
/// They are the caption at the top-left corner, the tip label, and the tick from the stone's
/// centre to the tip.
///
/// Fails when the marker draws nothing, draws in another color or somewhere else, loses its
/// caption, its tip label or its tick, or draws with the marker off.
#[test]
fn orientation_marker_draws_a_crown_pavilion_label_and_can_be_turned_off() {
    const SIZE: u32 = 128;
    let camera = Camera::new(0.0, 0.6, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let marker = SolidStyle::default().marker_color;
    let with = render_box(&camera, SIZE, &SolidStyle::default());
    let without = render_box(&camera, SIZE, &no_marker());
    let size = fl(SIZE);
    let radius = CachedMesh::from_mesh(unit_box_mesh())
        .expect("a test mesh is tiny")
        .marker_radius();
    let from = project(&camera, DVec3::ZERO, size, size).expect("the centre is in front");
    let to = project(&camera, DVec3::new(radius * 1.25, 0.0, 0.0), size, size).expect("in front");
    let (from, to) = ((from.0, from.1), (to.0, to.1));
    let caption = overlays::orientation_caption(&camera);
    assert_eq!(caption, "CROWN", "the camera looks down onto the crown");
    // The boxes of the shaped texts: the caption at the top-left corner, the tip label above
    // the end of the reference line.
    let mut text = Typesetter::new().expect("the fonts open");
    let caption_run = text.shape(caption, TextRole::SideCaption, 1.0);
    let caption_pen = (
        (8.0 - caption_run.ink.left).round(),
        (8.0 + caption_run.cap_height).round(),
    );
    let caption_rect = box_at(&caption_run, caption_pen);
    let tip_run = text.shape("0", TextRole::MarkerTip, 1.0);
    let tip_pen = (centred_pen(&tip_run, to.0, 0.0).0, (to.1 - 3.0).round());
    let tip_rect = box_at(&tip_run, tip_pen);
    let inside = |(x, y): (f32, f32), (x0, y0, x1, y1): (f32, f32, f32, f32)| {
        x >= x0 && x <= x1 && y >= y0 && y <= y1
    };
    let (mut in_caption, mut in_tip, mut on_tick) = (0_u32, 0_u32, 0_u32);
    let (with_pixels, _) = with.color().as_chunks::<4>();
    let (without_pixels, _) = without.color().as_chunks::<4>();
    for (index, (a, b)) in with_pixels.iter().zip(without_pixels).enumerate() {
        if a == b {
            continue;
        }
        let at = (
            fl(u32::try_from(index % 128).expect("small")),
            fl(u32::try_from(index / 128).expect("small")),
        );
        if inside(at, caption_rect) {
            // The corner is background: the anti-aliased glyph edges keep the marker color
            // (only their alpha varies).
            assert_eq!(
                a[..3],
                marker,
                "pixel {at:?} differs but is not marker colored"
            );
            in_caption += 1;
        } else if inside(at, tip_rect) {
            // Over the stone the glyph edges blend with the facet under them.
            in_tip += 1;
        } else {
            assert_eq!(
                a[..3],
                marker,
                "pixel {at:?} differs but is not marker colored"
            );
            assert!(
                distance_to_segment(at, from, to) <= 2.0,
                "pixel {at:?} is part of no marker element"
            );
            on_tick += 1;
        }
    }
    assert!(in_caption >= 5, "the caption CROWN has {in_caption} px");
    assert!(in_tip >= 1, "the tip label has {in_tip} px");
    let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs());
    assert!(
        fl(on_tick) >= steps,
        "the tick has {on_tick} px for {steps} steps"
    );
}
