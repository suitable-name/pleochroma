//! The rough scenarios of the zoning validation: the cube, the scanned-like mesh and their skins.

use std::{collections::BTreeMap, f64::consts::FRAC_PI_3};

use glam::DVec3;
use pleochroma_cut_core::rough_plan::{
    colour_fit::forward::{SurfaceClass, SurfaceMap},
    locate::box_mesh,
    shape::RoughMesh,
};

use super::{POSITIONS, STONE_N, SplitMix, u32_of};

// ---------------------------------------------------------------------------------------------
// Roughs
// ---------------------------------------------------------------------------------------------

/// The six rough scenarios of the validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoughKind {
    /// A 10 mm cube, polished.
    Cube,
    /// A scanned-like irregular mesh (noise-displaced icosphere), polished.
    Irregular,
    /// The irregular mesh with a frosted (GGX) skin.
    Frosted,
    /// The frosted mesh with polished windows towards the first two cameras.
    PolishedWindows,
    /// The cube with a holder (a post below it) in the rig.
    WithHolder,
    /// The irregular mesh immersed in a liquid of the stone's index.
    Immersion,
}

impl RoughKind {
    /// Every rough, in declaration order.
    pub const ALL: [Self; 6] = [
        Self::Cube,
        Self::Irregular,
        Self::Frosted,
        Self::PolishedWindows,
        Self::WithHolder,
        Self::Immersion,
    ];

    /// A label for messages.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cube => "cube",
            Self::Irregular => "irregular",
            Self::Frosted => "frosted",
            Self::PolishedWindows => "polished windows",
            Self::WithHolder => "holder",
            Self::Immersion => "immersion",
        }
    }

    /// Whether the main CPU tracer can render the scene (a convex polyhedron in air).
    #[must_use]
    pub const fn main_tracer_can_render(self) -> bool {
        matches!(self, Self::Cube)
    }
}

/// The 20 triangles of an icosahedron over the 12 vertices of [`icosphere_unit`], wound outward.
const ICOSAHEDRON_TRIANGLES: [[u32; 3]; 20] = [
    [0, 11, 5],
    [0, 5, 1],
    [0, 1, 7],
    [0, 7, 10],
    [0, 10, 11],
    [1, 5, 9],
    [5, 11, 4],
    [11, 10, 2],
    [10, 7, 6],
    [7, 1, 8],
    [3, 9, 4],
    [3, 4, 2],
    [3, 2, 6],
    [3, 6, 8],
    [3, 8, 9],
    [4, 9, 5],
    [2, 4, 11],
    [6, 2, 10],
    [8, 6, 7],
    [9, 8, 1],
];

fn edge_midpoint(
    vertices: &mut Vec<DVec3>,
    cache: &mut BTreeMap<(u32, u32), u32>,
    a: u32,
    b: u32,
) -> u32 {
    let key = (a.min(b), a.max(b));
    if let Some(&index) = cache.get(&key) {
        return index;
    }
    let middle = ((vertices[a as usize] + vertices[b as usize]) * 0.5).normalize();
    let index = u32_of(vertices.len());
    vertices.push(middle);
    cache.insert(key, index);
    index
}

/// A unit icosphere with `levels` midpoint subdivisions (20, 80, 320, ... triangles).
#[must_use]
pub fn icosphere_unit(levels: u32) -> (Vec<DVec3>, Vec<[u32; 3]>) {
    let phi = f64::midpoint(1.0, 5.0_f64.sqrt());
    let mut vertices: Vec<DVec3> = [
        DVec3::new(-1.0, phi, 0.0),
        DVec3::new(1.0, phi, 0.0),
        DVec3::new(-1.0, -phi, 0.0),
        DVec3::new(1.0, -phi, 0.0),
        DVec3::new(0.0, -1.0, phi),
        DVec3::new(0.0, 1.0, phi),
        DVec3::new(0.0, -1.0, -phi),
        DVec3::new(0.0, 1.0, -phi),
        DVec3::new(phi, 0.0, -1.0),
        DVec3::new(phi, 0.0, 1.0),
        DVec3::new(-phi, 0.0, -1.0),
        DVec3::new(-phi, 0.0, 1.0),
    ]
    .iter()
    .map(|v| v.normalize())
    .collect();
    let mut triangles = ICOSAHEDRON_TRIANGLES.to_vec();
    for _ in 0..levels {
        let mut cache = BTreeMap::new();
        let mut next = Vec::with_capacity(triangles.len() * 4);
        for &[a, b, c] in &triangles {
            let ab = edge_midpoint(&mut vertices, &mut cache, a, b);
            let bc = edge_midpoint(&mut vertices, &mut cache, b, c);
            let ca = edge_midpoint(&mut vertices, &mut cache, c, a);
            next.push([a, ab, ca]);
            next.push([b, bc, ab]);
            next.push([c, ca, bc]);
            next.push([ab, bc, ca]);
        }
        triangles = next;
    }
    (vertices, triangles)
}

/// The scanned-like rough: an icosphere of `levels` subdivisions (`20 * 4^levels` triangles) and
/// mean radius `radius_mm` whose radius varies by a smooth low-frequency field (about 12 percent)
/// plus 1.5 percent per-vertex noise. Radial displacement keeps it star-shaped, so it is a valid
/// closed mesh; the smallest radius stays above 0.86 of the mean. Deterministic.
#[must_use]
pub fn scanned_like_mesh(radius_mm: f64, seed: u64, levels: u32) -> RoughMesh {
    let (unit, triangles) = icosphere_unit(levels);
    let mut rng = SplitMix::new(seed);
    let points: Vec<DVec3> = unit
        .iter()
        .map(|u| {
            let smooth = 0.05f64.mul_add(
                2.3f64.mul_add(u.z, 0.6).sin(),
                0.07 * 1.9f64.mul_add(u.x, 1.3).sin() * (1.5 * u.y).cos(),
            );
            let noise = rng.uniform() - 0.5;
            *u * radius_mm * 0.03f64.mul_add(noise, 1.0 + smooth)
        })
        .collect();
    RoughMesh::new(&points, &triangles).expect("a closed star-shaped mesh")
}

/// The outline points on each side of the hexagonal prism of [`hexagonal_prism_mesh`].
const HEX_SIDE_SEGMENTS: u32 = 12;
/// The rows of vertices along the height of the prism, between the two caps.
const HEX_ROWS: u32 = 24;
/// The rings of vertices on each cap of the prism, the outline included.
const HEX_CAP_RINGS: u32 = 6;

/// One ring of vertices of the hexagonal prism.
struct HexLayer {
    /// The height of the ring, mm.
    z: f64,
    /// The size of the ring relative to the outline.
    scale: f64,
    /// The weight of the horizontal outward direction in the direction the roughness moves along.
    outward: f64,
    /// The weight of the vertical direction in that direction.
    up: f64,
}

/// The `6 * HEX_SIDE_SEGMENTS` points of the hexagonal outline, counter-clockwise from the corner on
/// the +X axis, so that the sides facing +Y and -Y are flat.
fn hexagon_outline(circumradius_mm: f64) -> Vec<DVec3> {
    let corner = |side: u32| {
        let angle = FRAC_PI_3 * f64::from(side);
        DVec3::new(
            circumradius_mm * angle.cos(),
            circumradius_mm * angle.sin(),
            0.0,
        )
    };
    (0..6 * HEX_SIDE_SEGMENTS)
        .map(|index| {
            let side = index / HEX_SIDE_SEGMENTS;
            let along = f64::from(index % HEX_SIDE_SEGMENTS) / f64::from(HEX_SIDE_SEGMENTS);
            corner(side).lerp(corner(side + 1), along)
        })
        .collect()
}

/// The rings of the prism from the inside of the top cap, down the lateral skin, to the inside of
/// the bottom cap.
fn hex_layers(half_height_mm: f64) -> Vec<HexLayer> {
    let cap_scale = |ring: u32| f64::from(ring) / f64::from(HEX_CAP_RINGS);
    let mut stack = Vec::new();
    for ring in 1..HEX_CAP_RINGS {
        stack.push(HexLayer {
            z: half_height_mm,
            scale: cap_scale(ring),
            outward: 0.0,
            up: 1.0,
        });
    }
    for row in 0..=HEX_ROWS {
        let fraction = f64::from(row) / f64::from(HEX_ROWS);
        let up = if row == 0 {
            1.0
        } else if row == HEX_ROWS {
            -1.0
        } else {
            0.0
        };
        stack.push(HexLayer {
            z: half_height_mm * (1.0 - fraction - fraction),
            scale: 1.0,
            outward: 1.0,
            up,
        });
    }
    for ring in (1..HEX_CAP_RINGS).rev() {
        stack.push(HexLayer {
            z: -half_height_mm,
            scale: cap_scale(ring),
            outward: 0.0,
            up: -1.0,
        });
    }
    stack
}

/// The vertices of the prism: every ring of `stack` over the `outline`, each moved along its
/// outward direction by a seeded amount of at most `roughness_mm` (scaled by the ring's size, so
/// the middle of a cap stays smooth), then the centre of the top cap and the centre of the bottom
/// cap.
fn hex_vertices(
    stack: &[HexLayer],
    outline: &[DVec3],
    half_height_mm: f64,
    roughness_mm: f64,
    rng: &mut SplitMix,
) -> Vec<DVec3> {
    let mut points = Vec::with_capacity(stack.len() * outline.len() + 2);
    for layer in stack {
        for base in outline {
            let flat = DVec3::new(base.x * layer.scale, base.y * layer.scale, layer.z);
            let outward = DVec3::new(base.x, base.y, 0.0).normalize_or_zero();
            let direction = (outward * layer.outward + DVec3::Z * layer.up).normalize_or_zero();
            let amplitude = roughness_mm * layer.scale * 2.0 * (rng.uniform() - 0.5);
            points.push(flat + direction * amplitude);
        }
    }
    points.push(DVec3::new(0.0, 0.0, half_height_mm));
    points.push(DVec3::new(0.0, 0.0, -half_height_mm));
    points
}

/// The triangles of the prism, wound outward: two per quad between neighbouring rings, then a fan
/// from each cap centre (the vertices after the rings) to the nearest ring.
fn hex_triangles(ring_count: u32, per_ring: u32) -> Vec<[u32; 3]> {
    let ring_start = |ring: u32| ring * per_ring;
    let top = ring_count * per_ring;
    let bottom = top + 1;
    let mut triangles = Vec::new();
    for layer in 0..ring_count - 1 {
        for index in 0..per_ring {
            let next = (index + 1) % per_ring;
            let above = ring_start(layer) + index;
            let above_next = ring_start(layer) + next;
            let below = ring_start(layer + 1) + index;
            let below_next = ring_start(layer + 1) + next;
            triangles.push([above, below, below_next]);
            triangles.push([above, below_next, above_next]);
        }
    }
    let last = ring_start(ring_count - 1);
    for index in 0..per_ring {
        let next = (index + 1) % per_ring;
        triangles.push([top, index, next]);
        triangles.push([bottom, last + next, last + index]);
    }
    triangles
}

/// A closed triangle mesh in the shape of a hexagonal prism with its axis along Z (a prismatic
/// crystal such as tourmaline): six lateral faces, two caps, `circumradius_mm` from the axis to a
/// corner (the corners lie on the X axis, the flat sides face +Y and -Y) and `half_height_mm`
/// above and below the origin.
///
/// The lateral faces and the caps are subdivided into rings of about 0.4 mm triangles, and every
/// vertex is moved along its outward direction by a seeded uniform amount in
/// `-roughness_mm ..= roughness_mm`, so that the skin is rough like a scan's and not six perfect
/// planes (the middle of a cap is moved less). With 0 the faces are exactly flat. Deterministic
/// for a `seed`. The subdivision is fixed for a prism of about 5 mm radius and 5 mm half height.
///
/// # Panics
///
/// When the mesh is not valid (a non-positive size).
#[must_use]
pub fn hexagonal_prism_mesh(
    circumradius_mm: f64,
    half_height_mm: f64,
    roughness_mm: f64,
    seed: u64,
) -> RoughMesh {
    let outline = hexagon_outline(circumradius_mm);
    let stack = hex_layers(half_height_mm);
    let mut rng = SplitMix::new(seed);
    let points = hex_vertices(&stack, &outline, half_height_mm, roughness_mm, &mut rng);
    let triangles = hex_triangles(u32_of(stack.len()), u32_of(outline.len()));
    RoughMesh::new(&points, &triangles).expect("a closed hexagonal prism")
}

/// The frosted surface with polished windows on the triangles that face the first two cameras.
fn polished_windows(mesh: &RoughMesh) -> SurfaceMap {
    let mut map = SurfaceMap::frosted(0.25);
    let directions: Vec<DVec3> = POSITIONS[..2]
        .iter()
        .map(|&(x, y, z)| DVec3::new(x, y, z).normalize())
        .collect();
    let vertices = mesh.vertices();
    for (index, triangle) in mesh.triangles().iter().enumerate() {
        let [a, b, c] = triangle.map(|i| vertices[i as usize]);
        let normal = (b - a).cross(c - a).normalize_or_zero();
        if directions.iter().any(|d| normal.dot(*d) > 0.8) {
            map = map.with_override(u32_of(index), SurfaceClass::Polished);
        }
    }
    map
}

/// A rough with its skin, holder and surrounding medium.
pub struct Rough {
    pub kind: RoughKind,
    pub mesh: RoughMesh,
    pub surfaces: SurfaceMap,
    /// The holder in the rig frame.
    pub holder: Option<RoughMesh>,
    /// The refractive index around the stone.
    pub surround_n: f64,
}

impl Rough {
    /// The rough of `kind`; `scale` multiplies all lengths (1 gives the 10 mm cube and the
    /// 14 mm irregular stone); `mesh_levels` is the subdivision of the irregular stone
    /// ([`scanned_like_mesh`]).
    #[must_use]
    pub fn build(kind: RoughKind, scale: f64, mesh_levels: u32) -> Self {
        let cube = || box_mesh(DVec3::splat(5.0 * scale)).expect("a cube");
        let scan = || scanned_like_mesh(7.0 * scale, 0x05CA_11ED, mesh_levels);
        let polished = SurfaceMap::polished();
        match kind {
            RoughKind::Cube => Self {
                kind,
                mesh: cube(),
                surfaces: polished,
                holder: None,
                surround_n: 1.0,
            },
            RoughKind::Irregular => Self {
                kind,
                mesh: scan(),
                surfaces: polished,
                holder: None,
                surround_n: 1.0,
            },
            RoughKind::Frosted => Self {
                kind,
                mesh: scan(),
                surfaces: SurfaceMap::frosted(0.2),
                holder: None,
                surround_n: 1.0,
            },
            RoughKind::PolishedWindows => {
                let mesh = scan();
                let surfaces = polished_windows(&mesh);
                Self {
                    kind,
                    mesh,
                    surfaces,
                    holder: None,
                    surround_n: 1.0,
                }
            }
            RoughKind::WithHolder => {
                let holder = box_mesh(DVec3::new(1.5, 1.5, 3.0) * scale)
                    .expect("a post")
                    .translated(DVec3::new(0.0, 0.0, -9.0 * scale))
                    .expect("a translated post");
                Self {
                    kind,
                    mesh: cube(),
                    surfaces: polished,
                    holder: Some(holder),
                    surround_n: 1.0,
                }
            }
            RoughKind::Immersion => Self {
                kind,
                mesh: scan(),
                surfaces: polished,
                holder: None,
                surround_n: STONE_N,
            },
        }
    }
}
