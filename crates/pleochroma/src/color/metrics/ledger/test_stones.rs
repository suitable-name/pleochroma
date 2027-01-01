//! The two exact stones of the ledger tests, built from planes: the Plate and the Roof.
//!
//! Their light can be followed by hand, so a test takes its expected values from a closed
//! series and not from the chain. The planes do not depend on the material: a test that needs
//! the same stone in another material puts its own into [`AnalyticStone::material`].
//!
//! The surface constants are the positions of the planes in their lists, which is how a facet
//! entry of a path names them.
//!
//! The one loader of the designs of the test library is here too.

use glam::{DMat3, Vec3};
use pleochroma_figure_golden::stones::{PLATE, ROOF, ROOF_HALF_LENGTH, ROOF_HALF_WIDTH};
use pleochroma_formats::asc::parse_asc;
use pleochroma_vault::test_designs::{self, TestDesign};

use super::{
    super::{pattern::pattern_cell_point, prepared::PreparedEval},
    CellSquare, Leaf, LeafKind, Ledger, PoseFrame, StoneOutline,
    appearance::cell_lightness,
    chain::{CellBuffers, CellOutcome, trace_cell},
    silhouette_half_extent,
};
use crate::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{Ray, camera::FACE_UP_PITCH},
    },
};

/// The table of the Plate, its face towards +y.
pub(super) const PLATE_TABLE: u16 = 0;
/// The bottom facet of the Plate, parallel to the table.
pub(super) const PLATE_BOTTOM: u16 = 1;
/// The four vertical walls of the Plate: +x, -x, +z and -z.
pub(super) const PLATE_WALLS: [u16; 4] = [2, 3, 4, 5];
/// The table of the Roof, its face towards +y.
pub(super) const ROOF_TABLE: u16 = 0;
/// The two pavilion planes of the Roof at 45 degrees: the one on the -x side, then the one on
/// the +x side.
pub(super) const ROOF_SLOPES: [u16; 2] = [1, 2];
/// The two vertical walls at the ends of the ridge, which runs along z: +z and -z.
pub(super) const ROOF_ENDS: [u16; 2] = [3, 4];
/// One analytic stone: its planes and the material it is made of.
pub(in crate::color::metrics) struct AnalyticStone {
    pub(in crate::color::metrics) planes: Vec<GpuFacetPlane>,
    pub(in crate::color::metrics) material: GemMaterial,
}

impl AnalyticStone {
    /// The evaluation context of the stone.
    pub(in crate::color::metrics) fn prepare(&self) -> PreparedEval<'_> {
        PreparedEval::new(StoneGeometry::planes_only(&self.planes), &self.material)
            .expect("an analytic stone has planes")
    }
}

/// A leaf that went through a stone, from a trace of the Plate: what a test outside the ledger
/// overwrites to hand [`cell_budget`](super::appearance::cell_budget) a cell of its own.
pub(in crate::color::metrics) fn traced_leaf() -> Leaf {
    let stone = plate(1.54);
    let mut cells = CellBuffers::new(false);
    let ray = Ray {
        origin: Vec3::new(0.3, 5.0, 0.0),
        dir: Vec3::NEG_Y,
    };
    trace_cell(&stone.prepare(), ray, &mut cells);
    *cells
        .leaves
        .iter()
        .find(|leaf| leaf.kind == LeafKind::Refracted)
        .expect("light leaves through the Plate")
}

/// The lightness of the cell of `ray`, summed here leaf by leaf from the chain's own leaves:
/// every direction is turned by `back`, `light` gives it its light, a light above white counts
/// as white, and the lightness is that of 3.5.4. `None` when the ray misses the stone.
///
/// The path the scintillation layer's values are compared with, apart from the layer's own.
pub(in crate::color::metrics) fn lightness_by_hand(
    eval: &PreparedEval<'_>,
    ray: Ray,
    back: DMat3,
    light: impl Fn(Vec3, bool) -> f32,
) -> Option<f32> {
    let mut cells = CellBuffers::new(false);
    if trace_cell(eval, ray, &mut cells) == CellOutcome::Miss {
        return None;
    }
    let mut brightness = 0.0_f64;
    for leaf in &cells.leaves {
        let dir = (back * leaf.dir.as_dvec3()).as_vec3();
        let received =
            f64::from(leaf.weight) * f64::from(light(dir, leaf.down_facing).clamp(0.0, 1.0));
        brightness += received;
    }
    Some(cell_lightness(crate::cast::f64_to_f32(brightness)))
}

/// The planes of a library design; `None`, with the library's own skip line, without it.
pub(in crate::color::metrics) fn library(design: TestDesign) -> Option<Vec<GpuFacetPlane>> {
    let text = test_designs::asc(design)?;
    let schedule = parse_asc(&text).expect("the library design parses");
    Some(StandardGemCuts::from_asc_schedule(&schedule))
}

/// The standard round brilliant and, with the design library, three of its designs.
pub(super) fn designs() -> Vec<(&'static str, Vec<GpuFacetPlane>)> {
    let mut designs = vec![(
        "standard round brilliant",
        StandardGemCuts::standard_round_brilliant(),
    )];
    for design in [
        TestDesign::RoundTrichecker12,
        TestDesign::ForFun,
        TestDesign::LargeTexasStar,
    ] {
        designs.extend(library(design).map(|planes| (design.name(), planes)));
    }
    designs
}

/// A colorless, singly refracting material of the refractive index `n` at every wavelength.
pub(in crate::color::metrics) fn colorless(n: f32) -> GemMaterial {
    GemMaterial::new_custom("analytic", n, 0.0, 0.0, [0.0, 0.0, 0.0])
}

/// The Plate of index `n`: a horizontal table, a horizontal bottom facet and vertical walls,
/// eight times as wide as it is thick, centered on the origin.
pub(in crate::color::metrics) fn plate(n: f32) -> AnalyticStone {
    AnalyticStone {
        planes: plate_planes(),
        material: colorless(n),
    }
}

/// The Roof of index `n`: a horizontal table over two pavilion planes at 45 degrees that meet
/// in a ridge along z, with vertical end walls; the ridge is four times as long as the Roof is
/// deep.
pub(in crate::color::metrics) fn roof(n: f32) -> AnalyticStone {
    AnalyticStone {
        planes: roof_planes(),
        material: colorless(n),
    }
}

/// The cells of the table-up `grid` x `grid` view of the Roof that lie on the stone in the
/// middle half of the ridge, as `(column, row)` in row order.
///
/// A ray through such a cell, rocked by up to 10 degrees along the ridge, meets no end wall.
pub(super) fn roof_middle_cells(grid: u16) -> Vec<(u16, u16)> {
    let outline = StoneOutline::measure(&roof_planes());
    let half = silhouette_half_extent(&outline, PoseFrame::of(0.0, FACE_UP_PITCH));
    (0..grid)
        .flat_map(|j| (0..grid).map(move |i| (i, j)))
        .filter(|&(i, j)| {
            // At the table-up view a column runs across the ridge and a row along it.
            let (across, along) =
                pattern_cell_point(half, grid, false, usize::from(j), usize::from(i));
            across.abs() < ROOF_HALF_WIDTH && along.abs() < 0.5 * ROOF_HALF_LENGTH
        })
        .collect()
}

/// An empty ledger of a `grid` x `grid` table-up square of the half side `half` about a stone
/// of the bounding `radius`, seen along the square's own direction: what a test writes its
/// cells into by hand. Its eye is `+y`.
pub(in crate::color::metrics) fn table_up_ledger(grid: u16, half: f32, radius: f32) -> Ledger {
    let center = PoseFrame::of(0.0, FACE_UP_PITCH);
    let square = CellSquare {
        center,
        grid,
        half,
        half_cell_shift: false,
    };
    Ledger::new(square, center, radius)
}

/// A table at `y = 0.5` over two slopes at `degrees` that meet in a ridge along z at
/// `y = -0.5`, with end walls 8 apart. Its slopes are surfaces 1 and 2.
pub(in crate::color::metrics) fn shallow_roof(degrees: f32) -> Vec<GpuFacetPlane> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    // Both slopes pass through the ridge, the line `x = 0, y = -0.5`.
    let slope = 0.5 * cos;
    [
        (Vec3::Y, 0.5),
        (Vec3::new(-sin, -cos, 0.0), slope),
        (Vec3::new(sin, -cos, 0.0), slope),
        (Vec3::Z, 4.0),
        (Vec3::NEG_Z, 4.0),
    ]
    .into_iter()
    .map(|(normal, offset)| GpuFacetPlane::new(normal, -offset))
    .collect()
}

/// The planes of one of the shared tables of the exact stones.
fn planes_of(table: &[([f32; 3], f32)]) -> Vec<GpuFacetPlane> {
    table
        .iter()
        .map(|&(normal, offset)| GpuFacetPlane::new(Vec3::from_array(normal), -offset))
        .collect()
}

/// The planes of the Plate, in the order of its surface constants.
fn plate_planes() -> Vec<GpuFacetPlane> {
    planes_of(&PLATE)
}

/// The planes of the Roof, in the order of its surface constants.
fn roof_planes() -> Vec<GpuFacetPlane> {
    planes_of(&ROOF)
}
