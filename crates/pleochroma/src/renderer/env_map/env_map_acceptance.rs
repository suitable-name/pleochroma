//! The blurred copy of an environment map that the optical figures read.
//!
//! A leaf of the figures is one direction. A source much smaller than the small motions of a
//! viewer would be hit at one camera position and missed a quarter of a degree further, so the
//! figures read the map through an acceptance cone of [`RIG_ACCEPTANCE_DEG`] degrees whose
//! weight [`acceptance_weight`] falls linearly from the axis to the rim.
//!
//! The copy is made in two steps, both in solid angle. The texels of the map are first laid
//! over a grid of half a degree, each giving every cell its luminance times the solid angle
//! the two share. Every cell then spreads that energy over the cells within the cone, its
//! shares adding up to one, so the cone moves light between neighboring directions and neither
//! adds nor removes any. The shares are balanced with one factor per row of the grid, so that a
//! uniform map also stays uniform. Four cells make one texel of the copy.

use std::f64::consts::PI;

use glam::Vec3;

use super::{EnvironmentMap, env_map_levels::texel_luminance};
use crate::{
    cast::{f32_to_i32, f64_to_f32, f64_to_usize},
    color::metrics::RIG_ACCEPTANCE_DEG,
};

/// Texels of the copy around the vertical axis.
const COPY_WIDTH: usize = 360;
/// Texels of the copy from pole to pole.
const COPY_HEIGHT: usize = 180;
/// Cells of the working grid per texel of the copy, along each side.
const SPLIT: usize = 2;
const FINE_WIDTH: usize = COPY_WIDTH * SPLIT;
const FINE_HEIGHT: usize = COPY_HEIGHT * SPLIT;
/// The largest relative error of the energy a cell gives away after balancing.
const BALANCE_TOLERANCE: f64 = 1.0e-12;
/// The most steps the balancing takes.
const BALANCE_STEPS: usize = 200;

/// The half angle of the acceptance cone, radians.
fn cone_radians() -> f64 {
    f64::from(RIG_ACCEPTANCE_DEG).to_radians()
}

/// The weight per steradian of a direction `theta` radians from the axis of the acceptance
/// cone: `(1 - theta / a) / (2 pi (1 - sin a / a))` within the half angle `a`, else 0.
///
/// Its integral over the sphere is 1.
pub fn acceptance_weight(theta: f64) -> f64 {
    let half_angle = cone_radians();
    if !(0.0..half_angle).contains(&theta) {
        return 0.0;
    }
    let norm = 2.0 * PI * (1.0 - half_angle.sin() / half_angle);
    (1.0 - theta / half_angle) / norm
}

/// A map seen through the acceptance cone, in the map's own frame.
pub struct AcceptanceLuminance {
    /// Rec. 709 luminance, row-major, row 0 at the north pole, laid out as the map is.
    texels: Vec<f32>,
    /// The luminance of white paper lying flat under the upper half of the copy.
    paper: f32,
}

impl std::fmt::Debug for AcceptanceLuminance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcceptanceLuminance")
            .field("paper", &self.paper)
            .finish_non_exhaustive()
    }
}

impl AcceptanceLuminance {
    /// The cosine-weighted sum over the upper half of the copy, divided by pi: the radiance of
    /// white paper under it. A turn of the map about the vertical axis does not change it.
    pub(crate) const fn paper(&self) -> f32 {
        self.paper
    }

    /// The bilinear lookup along `dir`, a direction in the map's frame.
    pub(crate) fn toward(&self, dir: Vec3) -> f32 {
        let (u, v) = EnvironmentMap::direction_to_uv(dir);
        let column = u * 360.0;
        let row = v * 180.0;
        let (fx, fy) = (column - 0.5, row - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let wrapped = |x: i32| usize::try_from(x.rem_euclid(360)).unwrap_or_default();
        let clamped = |y: i32| usize::try_from(y.clamp(0, 179)).unwrap_or_default();
        let (left, right) = (wrapped(f32_to_i32(x0)), wrapped(f32_to_i32(x0) + 1));
        let (upper, lower) = (clamped(f32_to_i32(y0)), clamped(f32_to_i32(y0) + 1));
        let blend = |y: usize| {
            let near = self.texels[y * COPY_WIDTH + left] * (1.0 - tx);
            let far = self.texels[y * COPY_WIDTH + right] * tx;
            near + far
        };
        let top = blend(upper) * (1.0 - ty);
        let bottom = blend(lower) * ty;
        top + bottom
    }

    /// The texels of the copy, `360 * 180` of them.
    #[cfg(test)]
    pub(crate) fn texels(&self) -> &[f32] {
        &self.texels
    }
}

/// The copy of an equirectangular map: `pixels` is row-major `width * height`, row 0 at the
/// north pole.
pub(super) fn build(width: usize, height: usize, pixels: &[[f32; 3]]) -> AcceptanceLuminance {
    let fine = spread(&resample(width, height, pixels));
    let mut texels = Vec::with_capacity(COPY_WIDTH * COPY_HEIGHT);
    let mut paper = 0.0_f64;
    for y in 0..COPY_HEIGHT {
        let top = (PI * y as f64 / COPY_HEIGHT as f64).cos();
        let bottom = (PI * (y + 1) as f64 / COPY_HEIGHT as f64).cos();
        let solid = 2.0 * PI / COPY_WIDTH as f64 * (top - bottom);
        let mut ring = 0.0_f64;
        for x in 0..COPY_WIDTH {
            let mut energy = 0.0_f64;
            for j in y * SPLIT..(y + 1) * SPLIT {
                let start = j * FINE_WIDTH + x * SPLIT;
                energy += fine[start..start + SPLIT].iter().sum::<f64>();
            }
            let mean = energy / solid;
            ring += mean;
            texels.push(f64_to_f32(mean));
        }
        if y < COPY_HEIGHT / 2 {
            // (1 / pi) of the integral of `cos(zenith angle)` over the ring is
            // `cos^2(top) - cos^2(bottom)`.
            let weight = (top - bottom) * (top + bottom);
            let share = ring / COPY_WIDTH as f64 * weight;
            paper += share;
        }
    }
    AcceptanceLuminance {
        texels,
        paper: f64_to_f32(paper),
    }
}

/// The energy (luminance times solid angle) of every cell of the working grid.
fn resample(width: usize, height: usize, pixels: &[[f32; 3]]) -> Vec<f64> {
    let mut energy = vec![0.0_f64; FINE_WIDTH * FINE_HEIGHT];
    let mut row = vec![0.0_f64; FINE_WIDTH];
    for y in 0..height {
        row.fill(0.0);
        spread_columns(&pixels[y * width..(y + 1) * width], &mut row);
        // Zenith angles in units of `pi / (height * FINE_HEIGHT)`, so the edges are whole.
        let (top, bottom) = (y * FINE_HEIGHT, (y + 1) * FINE_HEIGHT);
        let unit = PI / (height * FINE_HEIGHT) as f64;
        for j in top / height..=(bottom - 1) / height {
            let start = top.max(j * height);
            let end = bottom.min((j + 1) * height);
            let band = (start as f64 * unit).cos() - (end as f64 * unit).cos();
            let cells = &mut energy[j * FINE_WIDTH..(j + 1) * FINE_WIDTH];
            for (cell, &value) in cells.iter_mut().zip(&row) {
                let share = value * band;
                *cell += share;
            }
        }
    }
    energy
}

/// Adds the luminance times azimuth width of one row of the map to the columns of the working
/// grid.
fn spread_columns(texels: &[[f32; 3]], row: &mut [f64]) {
    let width = texels.len();
    // Azimuths in units of a turn over `width * FINE_WIDTH`, so the edges are whole.
    let unit = 2.0 * PI / (width * FINE_WIDTH) as f64;
    for (x, &texel) in texels.iter().enumerate() {
        let luminance = f64::from(texel_luminance(texel));
        let (left, right) = (x * FINE_WIDTH, (x + 1) * FINE_WIDTH);
        let (first, last) = (left / width, (right - 1) / width);
        for (m, column) in row.iter_mut().enumerate().take(last + 1).skip(first) {
            let overlap = right.min((m + 1) * width) - left.max(m * width);
            let share = luminance * (overlap as f64 * unit);
            *column += share;
        }
    }
}

/// The cells of one row of the working grid within the cone around a cell of another row.
struct Reach {
    /// The row reached.
    row: usize,
    /// Its cells, as [`row_kernel`] gives them.
    kernel: Vec<(usize, f64)>,
    /// The sum of the weights of `kernel`.
    sum: f64,
}

/// For every row of the working grid, the rows its cells reach.
fn reaches() -> Vec<Vec<Reach>> {
    let span = f64_to_usize((cone_radians() * FINE_HEIGHT as f64 / PI).ceil());
    let reached = |source: usize, row: usize| {
        let kernel = row_kernel(source, row);
        let sum = kernel.iter().map(|&(_, weight)| weight).sum();
        Reach { row, kernel, sum }
    };
    (0..FINE_HEIGHT)
        .map(|i| {
            (i.saturating_sub(span)..=(i + span).min(FINE_HEIGHT - 1))
                .map(|j| reached(i, j))
                .collect()
        })
        .collect()
}

/// One factor per row, so that a cell of row `i` gives the share `f_i f_j w s_j` to a cell of
/// row `j`, with `w` the cone weight between the two and `s_j` the solid angle of the latter.
///
/// The factors solve `f_i sum_j K_ij f_j = 1`, where `K_ij` is [`Reach::sum`]: every cell gives
/// away exactly its energy, and since `w` is symmetric, a cell also receives the energy of its
/// own solid angle from a uniform map.
fn row_factors(rows: &[Vec<Reach>]) -> Vec<f64> {
    let mut factors = vec![1.0_f64; rows.len()];
    for _ in 0..BALANCE_STEPS {
        // Never zero: the cell itself is reached.
        let given: Vec<f64> = rows
            .iter()
            .zip(&factors)
            .map(|(reached, &own)| {
                let sum: f64 = reached.iter().map(|to| to.sum * factors[to.row]).sum();
                own * sum
            })
            .collect();
        if given
            .iter()
            .all(|&total| (total - 1.0).abs() < BALANCE_TOLERANCE)
        {
            break;
        }
        // The damped step `f_i <- sqrt(f_i / sum_j K_ij f_j)`.
        for (factor, &total) in factors.iter_mut().zip(&given) {
            *factor /= total.sqrt();
        }
    }
    factors
}

/// The energy of every cell spread over the cells within the cone around it.
fn spread(energy: &[f64]) -> Vec<f64> {
    let mut out = vec![0.0_f64; energy.len()];
    let rows = reaches();
    let factors = row_factors(&rows);
    let sources = energy.as_chunks::<FINE_WIDTH>().0.iter();
    for ((row, reached), &own) in sources.zip(&rows).zip(&factors) {
        for (column, &value) in row.iter().enumerate() {
            if value == 0.0 {
                continue;
            }
            for to in reached {
                let share = value * own * factors[to.row];
                let cells = &mut out[to.row * FINE_WIDTH..(to.row + 1) * FINE_WIDTH];
                for &(offset, weight) in &to.kernel {
                    let part = share * weight;
                    cells[(column + offset) % FINE_WIDTH] += part;
                }
            }
        }
    }
    out
}

/// The cone weight times solid angle of the cells of row `target` around a cell of row
/// `source`, as `(columns further east, weight)`.
fn row_kernel(source: usize, target: usize) -> Vec<(usize, f64)> {
    let center = |row: usize| PI * (row as f64 + 0.5) / FINE_HEIGHT as f64;
    let edge = |row: usize| (PI * row as f64 / FINE_HEIGHT as f64).cos();
    let solid = 2.0 * PI / FINE_WIDTH as f64 * (edge(target) - edge(target + 1));
    let (from, to) = (center(source), center(target));
    let polar = (0.5 * (from - to)).sin().powi(2);
    let across = from.sin() * to.sin();
    let mut kernel = Vec::new();
    for m in 0..=FINE_WIDTH / 2 {
        // The haversine of the angle between the two cell centers, `m` columns apart.
        let half = (PI * m as f64 / FINE_WIDTH as f64).sin();
        let azimuthal = across * half * half;
        let theta = 2.0 * (polar + azimuthal).sqrt().min(1.0).asin();
        let weight = acceptance_weight(theta) * solid;
        // The angle only grows with `m`.
        if weight <= 0.0 {
            break;
        }
        kernel.push((m, weight));
        if m > 0 && m < FINE_WIDTH / 2 {
            kernel.push((FINE_WIDTH - m, weight));
        }
    }
    kernel
}

#[cfg(test)]
mod tests;
