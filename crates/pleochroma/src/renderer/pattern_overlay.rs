//! The rock maps of a pattern stack and the lookup of a stone point to its cell.
//!
//! The two layers are "Static when rocked" and "Viewer's reflection". Both come from the
//! tray-scored [`PatternStack`], not from the viewport's own light. The maps are plain CPU image
//! data; the warped live layers call [`pattern_cell_at`] per viewport pixel and
//! [`PatternLayer::contains`] on the cell it returns.
use super::optical_overlay::{on_diagonal, palette};
use crate::color::metrics::{CellState, PatternStack, REGION_OFF_STONE};

/// The period of the diagonal hatch on static cells, in map pixels (the Windowing layer's hatch
/// period in the optical overlay, so the two read as one family).
const HATCH_PERIOD: u32 = 7;

/// The brightness of a hatch line against the cell's fill.
const HATCH_SHADE: f32 = 0.6;

/// The alpha of a cell that carries the layer's mark.
const MARK_ALPHA: u8 = 255;

/// The alpha of an on-stone cell that does not carry the mark: a faint wash that shows the stone.
const FAINT_ALPHA: u8 = 60;

/// The wash color of an on-stone cell without the mark. A data color: a neutral grey with a cool
/// cast, so it never reads as one of the layer colors of the optical overlay.
const FAINT_RGB: [f32; 3] = [0.6, 0.6, 0.65];

/// The color of the region rings between center, mid and rim. A data color: near white, so it
/// shows on every layer color.
const RING_RGB: [f32; 3] = [0.95, 0.95, 0.95];

/// One of the two rock layers of Optical Diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PatternLayer {
    /// Cells whose lit state is the same in every pose of the stack, drawn hatched.
    StaticWhenRocked,
    /// Cells in the state `Observer` at the table-up pose.
    ViewerReflection,
}

impl PatternLayer {
    /// Whether the cell at `index` (row-major, `row * grid + col`) carries the layer's mark.
    ///
    /// A cell off the stone, or an index outside the stack, never does. A cell is "lit" when its
    /// state is `Lit`; it is static when that is the same in all poses.
    #[must_use]
    pub fn contains(self, stack: &PatternStack, index: usize) -> bool {
        if stack
            .region
            .get(index)
            .is_none_or(|&region| region == REGION_OFF_STONE)
        {
            return false;
        }
        let Some(first) = stack.poses.first().and_then(|pose| pose.cells.get(index)) else {
            return false;
        };
        match self {
            Self::ViewerReflection => first.state == CellState::Observer,
            Self::StaticWhenRocked => {
                let lit = first.state == CellState::Lit;
                stack.poses.iter().all(|pose| {
                    pose.cells
                        .get(index)
                        .is_some_and(|cell| (cell.state == CellState::Lit) == lit)
                })
            }
        }
    }

    /// The layer's color, display-referred `0..1` RGB. Both come from the optical overlay's own
    /// layer palette, so the maps match the live layers: Static takes the Extinction color and
    /// the viewer's reflection takes the Windowing color.
    #[must_use]
    const fn color(self, high_contrast: bool) -> [f32; 3] {
        let colors = palette(high_contrast);
        match self {
            Self::StaticWhenRocked => colors[1],
            Self::ViewerReflection => colors[0],
        }
    }
}

/// The grid size of a well-formed stack, or `None` when its vectors do not fit its grid.
fn grid_of(stack: &PatternStack) -> Option<usize> {
    let grid = usize::from(stack.grid);
    let cells = grid * grid;
    (grid > 0
        && stack.region.len() == cells
        && !stack.poses.is_empty()
        && stack.poses.iter().all(|pose| pose.cells.len() == cells))
    .then_some(grid)
}

/// An 8-bit channel from a `0..1` value: rounded, saturating (NaN is 0).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 before the cast"
)]
const fn to_byte(unit: f32) -> u8 {
    (unit * 255.0).round().clamp(0.0, 255.0) as u8
}

/// A pixel coordinate as `u32`, saturating.
fn to_coord(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// The RGBA bytes of a color at an alpha, scaled in brightness by `shade`.
const fn rgba(color: [f32; 3], shade: f32, alpha: u8) -> [u8; 4] {
    [
        to_byte(color[0] * shade),
        to_byte(color[1] * shade),
        to_byte(color[2] * shade),
        alpha,
    ]
}

/// The map pixel `(x, y)` of a `size`-pixel map is on a region ring: its right or lower
/// neighbor lies in another on-stone region.
fn on_ring(stack: &PatternStack, grid: usize, size: usize, x: usize, y: usize) -> bool {
    let region_at = |px: usize, py: usize| {
        stack
            .region
            .get((py * grid / size) * grid + px * grid / size)
            .copied()
            .unwrap_or(REGION_OFF_STONE)
    };
    let here = region_at(x, y);
    let differs = |other: u8| other != REGION_OFF_STONE && other != here;
    here != REGION_OFF_STONE
        && ((x + 1 < size && differs(region_at(x + 1, y)))
            || (y + 1 < size && differs(region_at(x, y + 1))))
}

/// The map of one layer as straight-alpha RGBA8, `size` by `size` pixels.
///
/// The layout is row-major, four bytes per pixel (R, G, B, A), the top row first. The map's x
/// axis is the stone's x axis and its y axis, downward, is the stone's z axis: pixel `(x, y)`
/// shows the cell in column `x * grid / size` and row `y * grid / size`, the cell array as the
/// stack holds it (the half-cell shift of a second grid is not drawn). Cells off the stone are
/// transparent. A cell that carries the layer's mark is filled in the layer's color (the static
/// layer hatches it with diagonal lines), every other on-stone cell gets a faint grey wash, and
/// the borders between the center, mid and rim regions are drawn as one-pixel rings.
///
/// Returns an empty vector for a `size` of 0, a stack whose vectors do not fit its grid, or a
/// stack without poses. `high_contrast` takes the overlay's high-contrast layer colors.
#[must_use]
pub fn pattern_map_rgba(
    stack: &PatternStack,
    layer: PatternLayer,
    size: u32,
    high_contrast: bool,
) -> Vec<u8> {
    let Some(grid) = grid_of(stack) else {
        return Vec::new();
    };
    let width = size as usize;
    let Some(bytes) = width.checked_mul(width).and_then(|n| n.checked_mul(4)) else {
        return Vec::new();
    };
    if width == 0 {
        return Vec::new();
    }
    let marked: Vec<bool> = (0..grid * grid)
        .map(|index| layer.contains(stack, index))
        .collect();
    let color = layer.color(high_contrast);
    let mut out = vec![0_u8; bytes];
    for (y, row) in out.chunks_exact_mut(width * 4).enumerate() {
        for (x, dst) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let index = (y * grid / width) * grid + x * grid / width;
            if stack.region[index] == REGION_OFF_STONE {
                continue;
            }
            let pixel = if on_ring(stack, grid, width, x, y) {
                rgba(RING_RGB, 1.0, MARK_ALPHA)
            } else if marked[index] {
                let hatched = layer == PatternLayer::StaticWhenRocked
                    && on_diagonal(to_coord(x), to_coord(y), HATCH_PERIOD);
                rgba(color, if hatched { HATCH_SHADE } else { 1.0 }, MARK_ALPHA)
            } else {
                rgba(FAINT_RGB, 1.0, FAINT_ALPHA)
            };
            dst.copy_from_slice(&pixel);
        }
    }
    out
}

/// The cell index along one axis of a point, or `None` outside `0..grid`.
///
/// `position` is the point's offset from the grid's first edge, in cells.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the position is checked to lie in 0..grid before the cast"
)]
fn axis_index(position: f32, grid: usize) -> Option<usize> {
    let floored = position.floor();
    (floored >= 0.0 && floored < grid as f32).then_some(floored as usize)
}

/// The cell of a stack that contains the stone point `(x, z)` on the girdle plane.
///
/// This is the exact inverse of `pattern_cell_point`: `half_extent` and `half_cell_shift` are the
/// ones the stack was traced with. Returns the row-major index (`row * grid + col`) into
/// `stack.region` and every pose's `cells`. `None` for a point outside the grid, for a cell off
/// the stone, for a malformed stack and for a `half_extent` that is not positive and finite.
#[must_use]
pub fn pattern_cell_at(
    stack: &PatternStack,
    half_extent: f32,
    half_cell_shift: bool,
    point: (f32, f32),
) -> Option<usize> {
    let grid = grid_of(stack)?;
    if !(half_extent.is_finite() && half_extent > 0.0 && point.0.is_finite() && point.1.is_finite())
    {
        return None;
    }
    let cell = 2.0 * half_extent / f32::from(stack.grid);
    let shift = if half_cell_shift { 0.5 } else { 0.0 };
    let along = |value: f32| axis_index((value + half_extent) / cell - shift, grid);
    let col = along(point.0)?;
    let row = along(point.1)?;
    let index = row * grid + col;
    (stack.region[index] != REGION_OFF_STONE).then_some(index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::metrics::{
        PatternCell, PatternPose, REGION_CENTER, REGION_RIM, pattern_cell_point,
    };

    const GRID: usize = 4;

    fn cell(state: CellState) -> PatternCell {
        PatternCell {
            state,
            zone: [0.0; 3],
            exit: [0.0; 3],
            path: 0,
        }
    }

    /// A 4 by 4 stack: corners off the stone, the middle four cells center, the rest rim.
    fn stack_with(poses: Vec<Vec<CellState>>) -> PatternStack {
        let mut region = vec![REGION_RIM; GRID * GRID];
        for index in [0, 3, 12, 15] {
            region[index] = REGION_OFF_STONE;
        }
        for index in [5, 6, 9, 10] {
            region[index] = REGION_CENTER;
        }
        PatternStack {
            grid: 4,
            region,
            poses: poses
                .into_iter()
                .map(|states| PatternPose {
                    cells: states.into_iter().map(cell).collect(),
                })
                .collect(),
        }
    }

    fn pixel(map: &[u8], size: usize, x: usize, y: usize) -> [u8; 4] {
        let at = (y * size + x) * 4;
        [map[at], map[at + 1], map[at + 2], map[at + 3]]
    }

    #[test]
    fn cell_at_inverts_cell_point() {
        let stack = stack_with(vec![vec![CellState::Unlit; 16]]);
        for shift in [false, true] {
            for row in 0..GRID {
                for col in 0..GRID {
                    let (x, z) = pattern_cell_point(1.7, 4, shift, row, col);
                    let index = row * GRID + col;
                    let expected = (stack.region[index] != REGION_OFF_STONE).then_some(index);
                    assert_eq!(pattern_cell_at(&stack, 1.7, shift, (x, z)), expected);
                }
            }
        }
    }

    #[test]
    fn cell_at_rejects_outside_points() {
        let stack = stack_with(vec![vec![CellState::Unlit; 16]]);
        assert_eq!(pattern_cell_at(&stack, 2.0, false, (2.5, 0.0)), None);
        assert_eq!(pattern_cell_at(&stack, 2.0, false, (0.0, -2.5)), None);
        assert_eq!(pattern_cell_at(&stack, 2.0, false, (f32::NAN, 0.0)), None);
        assert_eq!(pattern_cell_at(&stack, 0.0, false, (0.0, 0.0)), None);
        // The strip of half a cell at the low edge lies outside a shifted grid.
        assert_eq!(pattern_cell_at(&stack, 2.0, true, (-1.9, 0.0)), None);
        // An off-stone corner cell has no cell.
        assert_eq!(pattern_cell_at(&stack, 2.0, false, (-1.5, -1.5)), None);
        // A point in a center cell does.
        assert_eq!(pattern_cell_at(&stack, 2.0, false, (0.5, -0.5)), Some(6));
    }

    #[test]
    fn viewer_reflection_marks_observer_cells_of_the_first_pose() {
        let mut first = vec![CellState::Unlit; 16];
        first[5] = CellState::Observer;
        first[0] = CellState::Observer;
        let mut second = vec![CellState::Unlit; 16];
        second[6] = CellState::Observer;
        let stack = stack_with(vec![first, second]);
        let layer = PatternLayer::ViewerReflection;
        assert!(layer.contains(&stack, 5));
        assert!(!layer.contains(&stack, 6));
        assert!(!layer.contains(&stack, 0), "off the stone");
        assert!(!layer.contains(&stack, 99), "outside the stack");
        let map = pattern_map_rgba(&stack, layer, 8, false);
        assert_eq!(map.len(), 8 * 8 * 4);
        assert_eq!(pixel(&map, 8, 2, 2), [0, 166, 255, MARK_ALPHA]);
        assert_eq!(pixel(&map, 8, 4, 4)[3], FAINT_ALPHA);
        assert_eq!(pixel(&map, 8, 0, 0), [0, 0, 0, 0], "off the stone");
    }

    #[test]
    fn static_layer_needs_the_same_lit_state_in_every_pose() {
        let mut first = vec![CellState::Unlit; 16];
        first[5] = CellState::Lit;
        first[10] = CellState::Lit;
        let mut second = first.clone();
        second[10] = CellState::Unlit;
        second[1] = CellState::Leak;
        let stack = stack_with(vec![first, second]);
        let layer = PatternLayer::StaticWhenRocked;
        assert!(layer.contains(&stack, 5), "lit in both poses");
        assert!(!layer.contains(&stack, 10), "lit, then not lit");
        assert!(layer.contains(&stack, 1), "not lit in both poses");
        let map = pattern_map_rgba(&stack, layer, 8, false);
        assert_eq!(pixel(&map, 8, 2, 2)[3], MARK_ALPHA);
        assert_eq!(pixel(&map, 8, 4, 4)[3], FAINT_ALPHA);
    }

    #[test]
    fn rings_separate_the_regions() {
        let stack = stack_with(vec![vec![CellState::Unlit; 16]]);
        let map = pattern_map_rgba(&stack, PatternLayer::ViewerReflection, 8, false);
        // Pixel (1, 2) is in the rim cell left of the center cell (1, 1).
        assert_eq!(pixel(&map, 8, 1, 2), [242, 242, 242, MARK_ALPHA]);
        // Pixel (2, 2) is inside the center region.
        assert_eq!(pixel(&map, 8, 2, 2)[3], FAINT_ALPHA);
    }

    #[test]
    fn malformed_input_gives_an_empty_map() {
        let mut stack = stack_with(vec![vec![CellState::Unlit; 16]]);
        let layer = PatternLayer::ViewerReflection;
        assert_eq!(pattern_map_rgba(&stack, layer, 0, false), [] as [u8; 0]);
        stack.region.pop();
        assert_eq!(pattern_map_rgba(&stack, layer, 8, false), [] as [u8; 0]);
        assert_eq!(pattern_cell_at(&stack, 2.0, false, (0.5, -0.5)), None);
        stack.region.push(REGION_RIM);
        stack.poses.clear();
        assert_eq!(pattern_map_rgba(&stack, layer, 8, false), [] as [u8; 0]);
    }
}
