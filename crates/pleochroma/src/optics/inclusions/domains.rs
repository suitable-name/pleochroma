//! The deterministic domain map of a Bragg structure.
//!
//! Opal and labradorite are made of ordered domains: patches in which the silica spheres (opal)
//! or the exsolution lamellae (labradorite) share one orientation and one lattice spacing. The
//! map is procedural, with no texture: a jittered grid of cell size `s`, a seed point
//! `p_c = (c + jitter(c, seed)) s` in every cell `c = floor(x / s)`, and the domain at `x`
//! is the one whose seed point is nearest among the 27 cells around `x`. Everything a domain owns
//! (whether it is active, its normal-incidence Bragg wavelength, its lattice normal) is a hash of
//! its id, so the map is a pure function of `(seed, x)` and can be rebuilt bit for bit anywhere, on
//! the GPU included (the hash is [`hash_u32`]; the floats are `(h >> 8) / 2^24`, exact in `f32`).
//!
//! The patterns follow from the cell size alone: a small cell is Pinfire, a large one Harlequin
//! or Broad Flash.

use super::bragg::BraggStructure;
use crate::optics::raytracer::sampling::hash_u32;
use glam::Vec3;
use std::f32::consts::TAU;

/// Hash salts: one per quantity drawn from a cell or domain, so the quantities are independent.
const SALT_JITTER_X: u32 = 0x9E37_79B9;
const SALT_JITTER_Y: u32 = 0x7F4A_7C15;
const SALT_JITTER_Z: u32 = 0xF39C_C060;
const SALT_ID: u32 = 0x85EB_CA77;
const SALT_ACTIVE: u32 = 0x68E3_1DA4;
const SALT_COLOR_A: u32 = 0xB529_7A4D;
const SALT_COLOR_B: u32 = 0x1B56_C4E9;
const SALT_NORMAL_A: u32 = 0x2C1B_3C6D;
const SALT_NORMAL_B: u32 = 0x297A_2D39;

/// One ordered patch of the structure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Domain {
    /// The domain's id: a hash of its cell and the structure's seed.
    pub id: u32,
    /// The cell whose seed point defines the domain.
    pub cell: [i32; 3],
    /// Whether the patch reflects at all (`false` leaves a clear gap).
    pub active: bool,
    /// The Bragg wavelength at normal incidence, nanometres.
    pub lambda_b0_nm: f32,
    /// The unit lattice normal (the (111) plane normal of opal, the lamella normal of
    /// labradorite).
    pub normal: Vec3,
}

/// `h` as a float in `[0, 1)`, exactly: the top 24 bits over `2^24`.
fn unit_float(h: u32) -> f32 {
    (h >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// A hash of the cell `cell`, the structure seed and a quantity `salt`.
fn cell_hash(cell: [i32; 3], seed: u32, salt: u32) -> u32 {
    cell_hash_from(hash_u32(seed ^ salt), cell)
}

/// [`cell_hash`] from the part that depends only on the seed and the salt, `hash_u32(seed ^
/// salt)`, which a search over many cells computes once.
fn cell_hash_from(seed_salt_hash: u32, cell: [i32; 3]) -> u32 {
    let mut h = seed_salt_hash;
    for c in cell {
        h = hash_u32(h ^ c.cast_unsigned());
    }
    h
}

/// The seed-and-salt parts of the three jitter hashes of a structure.
fn jitter_hashes(seed: u32) -> [u32; 3] {
    [SALT_JITTER_X, SALT_JITTER_Y, SALT_JITTER_Z].map(|salt| hash_u32(seed ^ salt))
}

/// One more stage of the three chained jitter hashes: `hash_u32(h ^ c)` for each component, with
/// `c` the next cell coordinate. [`cell_hash_from`] is three of these in a row, so a search over
/// the 27 cells keeps the x stage per `dx` and the y stage per `dy`.
fn jitter_stage(h: [u32; 3], c: i32) -> [u32; 3] {
    h.map(|part| hash_u32(part ^ c.cast_unsigned()))
}

/// The seed point of `cell` from its three finished jitter hashes (x, y, z).
fn seed_point_of(hashes: [u32; 3], cell_size: f32, cell: [i32; 3]) -> Vec3 {
    let jitter = Vec3::new(
        unit_float(hashes[0]),
        unit_float(hashes[1]),
        unit_float(hashes[2]),
    );
    (Vec3::new(cell[0] as f32, cell[1] as f32, cell[2] as f32) + jitter) * cell_size
}

/// [`seed_point`] with the [`jitter_hashes`] of the structure's seed given.
fn seed_point_with(jitter_hashes: &[u32; 3], cell_size: f32, cell: [i32; 3]) -> Vec3 {
    let hashes = jitter_hashes.map(|h| cell_hash_from(h, cell));
    seed_point_of(hashes, cell_size, cell)
}

/// The cell containing `p` for cells of side `cell_size`. A cell index of a point inside a stone
/// is far inside `i32`; the conversion saturates like `as`.
#[must_use]
pub fn cell_of(cell_size: f32, p: Vec3) -> [i32; 3] {
    let cell = (p / cell_size).floor().as_ivec3();
    [cell.x, cell.y, cell.z]
}

/// The seed point of `cell`: the cell's corner plus a hashed jitter inside it, in the
/// coordinates the domain map is laid out in (see [`BraggStructure::lattice_from_world`]).
#[must_use]
pub fn seed_point(structure: &BraggStructure, cell: [i32; 3]) -> Vec3 {
    seed_point_with(&jitter_hashes(structure.seed), structure.cell_size, cell)
}

/// The domain with the nearest seed point to the world point `p`, searching the 27 cells around
/// it. The point is looked up at `lattice_from_world * p`, and the domain's normal is a world
/// direction.
///
/// A tie (a point exactly equidistant from two seed points) goes to the cell met first in the
/// fixed `x, y, z` loop order; ties have measure zero.
#[must_use]
pub fn domain_at(structure: &BraggStructure, p: Vec3) -> Domain {
    domain_of_cell(structure, nearest_cell(structure, structure.to_lattice(p)))
}

/// The domain of [`domain_at`] when it reflects; `None` for a clear gap, without computing its
/// color and normal.
#[must_use]
pub fn active_domain_at(structure: &BraggStructure, p: Vec3) -> Option<Domain> {
    let cell = nearest_cell(structure, structure.to_lattice(p));
    let active = cell_is_active(structure, cell);
    active.then(|| domain_of_cell_with(structure, cell, true))
}

/// The cell whose seed point is nearest to `p_lattice` (a point of the domain map's own
/// coordinates), among the 27 cells around it.
///
/// For a point near a cell corner the true nearest seed can lie two cells out, so the map is a
/// 27-cell approximation of the Voronoi diagram. It is kept because the WGSL twin
/// (`shaders/transport_physics/12_bragg_domains.wgsl`) and the pinned goldens use it.
///
/// Every cell is visited, in a fixed order and without a data-dependent skip: the compiler turns
/// this loop into vector code, which is as fast as a search that leaves cells out.
fn nearest_cell(structure: &BraggStructure, p_lattice: Vec3) -> [i32; 3] {
    let home = cell_of(structure.cell_size, p_lattice);
    let jitter_hashes = jitter_hashes(structure.seed);
    let mut best = home;
    let mut best_d2 = f32::INFINITY;
    for dx in -1..=1 {
        let hx = jitter_stage(jitter_hashes, home[0] + dx);
        for dy in -1..=1 {
            let hy = jitter_stage(hx, home[1] + dy);
            for dz in -1..=1 {
                let cell = [home[0] + dx, home[1] + dy, home[2] + dz];
                let hz = jitter_stage(hy, cell[2]);
                let d2 =
                    (seed_point_of(hz, structure.cell_size, cell) - p_lattice).length_squared();
                if d2 < best_d2 {
                    best_d2 = d2;
                    best = cell;
                }
            }
        }
    }
    best
}

/// Whether the domain of `cell` reflects at all.
fn cell_is_active(structure: &BraggStructure, cell: [i32; 3]) -> bool {
    unit_float(cell_hash(cell, structure.seed, SALT_ACTIVE)) < structure.coverage
}

/// Everything a domain owns, from its cell (a cell of the domain map's own coordinates). The
/// normal is a world direction: a random opal normal is turned back by `lattice_from_world^T`.
#[must_use]
pub fn domain_of_cell(structure: &BraggStructure, cell: [i32; 3]) -> Domain {
    domain_of_cell_with(structure, cell, cell_is_active(structure, cell))
}

/// [`domain_of_cell`] for a caller that already knows whether the cell reflects.
///
/// The arithmetic is the WGSL twin's, operation for operation and unfused (the pinned goldens use
/// it): each product and sum is bound to a name so it stays one rounded operation.
fn domain_of_cell_with(structure: &BraggStructure, cell: [i32; 3], active: bool) -> Domain {
    let seed = structure.seed;
    let id = cell_hash(cell, seed, SALT_ID);

    // The normal-incidence Bragg wavelength: Gaussian about the middle of the color range with a
    // quarter of its width as the standard deviation (Box-Muller), clamped to the range.
    let u1 = unit_float(cell_hash(cell, seed, SALT_COLOR_A)).max(1e-7);
    let u2 = unit_float(cell_hash(cell, seed, SALT_COLOR_B));
    let normal_draw = (-2.0 * u1.ln()).sqrt() * (TAU * u2).cos();
    let (low, high) = (structure.lambda_low_nm, structure.lambda_high_nm);
    let range_sum = low + high;
    let middle = 0.5 * range_sum;
    let quarter_width = 0.25 * (high - low);
    let offset = quarter_width * normal_draw;
    let lambda_b0_nm = (middle + offset).clamp(low, high);

    let normal = if structure.normal == Vec3::ZERO {
        // Opal: a uniformly random lattice orientation.
        let two_u = 2.0 * unit_float(cell_hash(cell, seed, SALT_NORMAL_A));
        let z = 1.0 - two_u;
        let phi = TAU * unit_float(cell_hash(cell, seed, SALT_NORMAL_B));
        let z_squared = z * z;
        let r = (1.0 - z_squared).max(0.0).sqrt();
        structure.lattice_to_world(Vec3::new(r * phi.cos(), r * phi.sin(), z))
    } else {
        // Already a world direction: `BraggStructure::rotated` turns it with the stone.
        structure.normal
    };
    Domain {
        id,
        cell,
        active,
        lambda_b0_nm,
        normal,
    }
}
