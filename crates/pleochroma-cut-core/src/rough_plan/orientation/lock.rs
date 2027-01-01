//! Lock: keep a stone and plan the rest of the rough around it.
//!
//! A locked stone's PIECE (the sawn box, clipped by the rough's own planes) becomes an inclusion
//! shell of the rough with margin 0: a closed solid inside the rough where no stone may go. The
//! shell still counts as rough material (see the mesh `inclusion` module). A re-plan then
//!
//! - runs on the SHAPED path, also for a block rough (a rough with an inclusion is a mesh rough;
//!   [`rough_with_locked_pieces`] turns a convex rough into one first, moved so its bounding box
//!   starts at the origin as every imported rough is, which [`LockedRough::offset_mm`] reports);
//! - keeps the locked piece out;
//! - lists the locked stone first, outside the cut plan: the guillotine cut plan of the rest
//!   cannot in general be cut around a piece in the interior, so the results say
//!   [`LOCKED_FIRST_NOTE`]. This limitation is stated in the manual too.
//!
//! A rough that is a mesh (a scan, a notch) has air between its convex outline and its surface;
//! a piece beside such air is clipped to the material before it becomes a shell (see
//! [`locked_shell_around`]). A block, cylinder or pebble with inclusions of its own is a mesh
//! rough too: its pieces are cut back by the walls of those inclusions the same way, and each
//! locked stone needs its corners.
//!
//! The planner window keeps the locked stones and calls these functions; this module is the
//! geometry and the data, with no window state.

use std::fmt;

use glam::DVec3;
use pleochroma::geometry::stone_metrics::measure_solid_with_vertices;

use crate::rough_plan::{
    PlacedStone, RoughBase, RoughLayout, RoughModel,
    fit::DesignHull,
    shape::{HullError, InclusionFault, InclusionSet, MeshError, RoughMesh, ShapeError, hull},
    stone_preform::piece_box_halfspaces,
};

/// How far inside the piece box and the rough's planes a locked shell lies, in mm (a tenth of a
/// micrometre: far below anything a saw cuts).
const SHELL_INSET_MM: f64 = 1e-4;

/// How far a corner of the locked stone may lie past a wall of the mesh before the wall counts
/// as passing through the stone, in mm (a micrometre).
const STONE_TOLERANCE_MM: f64 = 1e-3;

/// Most rounds of cutting back a shell against a mesh; each round adds the walls it meets.
const CLIP_ROUNDS: usize = 32;

/// What the results say next to a plan that has locked stones.
pub const LOCKED_FIRST_NOTE: &str =
    "The locked stone is cut first; the slabs below are for the remaining rough.";

/// Why a piece could not be locked into the rough.
#[derive(Debug, Clone, PartialEq)]
pub enum LockError {
    /// The stone's piece box is not a usable solid.
    PieceUnusable,
    /// The piece's solid is not a usable closed mesh.
    PieceMesh(MeshError),
    /// The rough could not be measured or turned into a mesh rough.
    Rough(RoughFault),
    /// The piece does not lie in the rough's material (it reaches the surface, or crosses
    /// another locked piece).
    Shell(ShellFault),
}

/// Why the rough could not be measured or turned into a mesh rough.
#[derive(Debug, Clone, PartialEq)]
pub enum RoughFault {
    /// The rough's own shape is not valid.
    Shape(ShapeError),
    /// The rough's corners are not a usable hull.
    Hull(HullError),
    /// The rough has no volume.
    NoVolume,
}

/// Why a piece does not lie in the rough's material.
#[derive(Debug, Clone, PartialEq)]
pub enum ShellFault {
    /// Locked stone `stone` (0-based, in the order given) fails the inclusion check: it reaches
    /// the surface, lies outside the material, or crosses another locked piece or an inclusion.
    Inclusion {
        /// The locked stone, 0-based.
        stone: usize,
        /// What is wrong with its shell.
        fault: InclusionFault,
    },
    /// The rough with its pieces is not valid for another reason.
    Shape(ShapeError),
    /// The pieces cannot be added to the rough's mesh.
    Hull(HullError),
    /// The clipped shell is not a usable closed mesh.
    Mesh(MeshError),
    /// A wall of the rough passes through the stone, so the piece cannot be cut back to the
    /// material.
    WallThroughStone,
    /// The rough is a mesh and locked stone `stone` (0-based, in the order given) came without
    /// corners, so no wall of the mesh can be checked against it.
    OutlineUnknown {
        /// The locked stone, 0-based.
        stone: usize,
    },
}

impl fmt::Display for RoughFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape(error) => write!(f, "{error}"),
            Self::Hull(error) => write!(f, "{error}"),
            Self::NoVolume => f.write_str("the rough has no volume"),
        }
    }
}

impl fmt::Display for ShellFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Inclusion { stone, fault } => write!(
                f,
                "locked stone {}: {fault}. Move the stone or remove the lock.",
                stone + 1
            ),
            Self::Shape(error) => write!(f, "{error}"),
            Self::Hull(error) => write!(f, "{error}"),
            Self::Mesh(error) => write!(f, "{error}"),
            Self::WallThroughStone => f.write_str(
                "a wall of the rough passes through the stone, so its piece cannot be cut \
                 back to the material. Move the stone or remove the lock.",
            ),
            Self::OutlineUnknown { stone } => write!(
                f,
                "locked stone {}: its design has no usable outline, so the walls of the rough \
                 cannot be checked against the stone. Plan the design again to measure it, or \
                 remove the lock.",
                stone + 1
            ),
        }
    }
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PieceUnusable => f.write_str("The locked stone's piece is not a usable solid."),
            Self::PieceMesh(error) => {
                write!(f, "The locked stone's piece is not a usable solid: {error}")
            }
            Self::Rough(why) => write!(f, "The rough cannot take a locked piece: {why}"),
            Self::Shell(why) => write!(f, "The locked piece does not fit the rough: {why}"),
        }
    }
}

impl std::error::Error for LockError {}

/// The [`LockError::Shell`] of a failed check of a rough whose own `own` inclusions are followed
/// by the locked pieces: a failing piece is numbered as a locked stone, not as an inclusion the
/// user does not have.
pub(super) fn shell_error(error: &ShapeError, own: usize) -> LockError {
    match *error {
        ShapeError::Inclusion { index, reason }
            if index >= own
                && !matches!(
                    reason,
                    InclusionFault::TooComplex | InclusionFault::Unusable
                ) =>
        {
            LockError::Shell(ShellFault::Inclusion {
                stone: index - own,
                fault: reason,
            })
        }
        _ => LockError::Shell(ShellFault::Shape(error.clone())),
    }
}

/// A rough with the locked pieces left out, and the move between its frame and the original.
#[derive(Debug, Clone, PartialEq)]
pub struct LockedRough {
    /// The rough to plan: a mesh rough with the pieces as inclusions (its orientation and cuts
    /// are the original's).
    pub model: RoughModel,
    /// The original frame is this far from the model's: `original = model + offset_mm`. Zero for
    /// a rough that was a mesh already. [`restore_frame`] undoes it on a plan's layouts.
    pub offset_mm: [f64; 3],
}

/// The convex solid `n . p <= d` of `planes` as a closed mesh (vertices and fan-triangulated
/// faces, wound outward). Coincident planes count once; a plane that touches the solid in fewer
/// than three corners is redundant and skipped.
///
/// # Errors
///
/// [`LockError::PieceUnusable`] when the planes bound no volume, [`LockError::PieceMesh`] when
/// the solid is not a usable mesh.
fn convex_mesh(planes: &[(DVec3, f64)], shift: DVec3) -> Result<RoughMesh, LockError> {
    let mut distinct: Vec<(DVec3, f64)> = Vec::with_capacity(planes.len());
    let scale = planes
        .iter()
        .map(|(_, d)| d.abs())
        .fold(1e-12_f64, f64::max);
    for &(n, d) in planes {
        if !distinct
            .iter()
            .any(|&(m, e)| (m - n).length() < 1e-9 && (e - d).abs() <= 1e-9 * scale)
        {
            distinct.push((n, d));
        }
    }
    let (_, corners) = measure_solid_with_vertices(&distinct).ok_or(LockError::PieceUnusable)?;
    if corners.len() < 4 {
        return Err(LockError::PieceUnusable);
    }
    let index = |i: usize| u32::try_from(i).map_err(|_| LockError::PieceUnusable);
    let eps = 1e-7 * scale;
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for &(n, d) in &distinct {
        let mut face: Vec<usize> = (0..corners.len())
            .filter(|&i| (n.dot(corners[i]) - d).abs() <= eps)
            .collect();
        if face.len() < 3 {
            continue;
        }
        let centre = face.iter().map(|&i| corners[i]).sum::<DVec3>() / face.len() as f64;
        let u = (corners[face[0]] - centre).normalize_or_zero();
        let w = n.cross(u);
        face.sort_by(|&a, &b| {
            let angle = |i: usize| {
                let p = corners[i] - centre;
                p.dot(w).atan2(p.dot(u))
            };
            angle(a).total_cmp(&angle(b))
        });
        for k in 1..face.len() - 1 {
            tris.push([index(face[0])?, index(face[k])?, index(face[k + 1])?]);
        }
    }
    let moved: Vec<DVec3> = corners.iter().map(|&c| c - shift).collect();
    RoughMesh::new(&moved, &tris).map_err(LockError::PieceMesh)
}

/// The shell of `stone`'s piece: the sawn box clipped by `rough_halfspaces`.
///
/// The half-spaces are the rough's own planes (rough frame, mm); the shell is a closed mesh moved
/// by `-shift` (the frame of the model the shell goes into; zero for the original frame).
///
/// # Errors
///
/// [`LockError::PieceUnusable`] when the piece is not a solid.
pub fn locked_shell(
    stone: &PlacedStone,
    rough_halfspaces: &[(DVec3, f64)],
    shift: [f64; 3],
) -> Result<RoughMesh, LockError> {
    locked_shell_around(stone, rough_halfspaces, shift, None, &[])
}

/// [`locked_shell`] for a rough that is a mesh, for a stone that knows its own corners.
///
/// `mesh` is in the frame of `rough_halfspaces`; `stone_vertices` are the stone's corners in the
/// frame of `rough_halfspaces` (the rough frame, mm, not moved by `shift`).
///
/// The sawn piece beside a notch or under a scan's surface holds air that the convex outline
/// does not know of, and a shell that reaches the surface is refused. The shell is therefore
/// cut back by the planes of the mesh's triangles that meet it, one wall at a time, each kept
/// on the side of the stone's centre (the cutting-plane rule of the fit), until no triangle
/// meets it. The result is a convex solid in the material that contains the stone's centre.
/// With `None` and no corners it is [`locked_shell`].
///
/// A wall of the mesh that would cut the shell is added only when every corner of the stone lies
/// on its material side (to within a micrometre); a wall that slices through the stone itself
/// would leave a shell that does not hold it, so the lock is refused instead. A shell that is
/// returned holds every corner of the stone.
///
/// # Errors
///
/// [`LockError::PieceUnusable`] when the piece is not a solid, [`LockError::Shell`] when a wall
/// of the mesh passes through the stone.
pub fn locked_shell_around(
    stone: &PlacedStone,
    rough_halfspaces: &[(DVec3, f64)],
    shift: [f64; 3],
    mesh: Option<&RoughMesh>,
    stone_vertices: &[DVec3],
) -> Result<RoughMesh, LockError> {
    let faces = piece_box_halfspaces(stone).ok_or(LockError::PieceUnusable)?;
    // Every plane moves in by a hair, so a piece that rests on the rough's surface (or on a
    // cut) does not share a face with it: the shell then lies strictly in the material, where
    // the mesh accepts an inclusion.
    let mut planes: Vec<(DVec3, f64)> = faces
        .iter()
        .chain(rough_halfspaces)
        .map(|&(n, d)| (n, d - SHELL_INSET_MM))
        .collect();
    if let Some(mesh) = mesh {
        let centre = DVec3::from_array(stone.pose.center_mm);
        clip_to_material(&mut planes, mesh, centre, stone_vertices)?;
    }
    convex_mesh(&planes, DVec3::from_array(shift))
}

/// The corners of `stone` in the rough frame, in mm, for the `stone_vertices` of
/// [`locked_shell_around`] and the `corners` of [`rough_with_locked_pieces`].
///
/// With the stone's design outline `hull` these are its vertices under the stone's pose. A box
/// stone (the planner's own form, which is its axis-aligned box) takes `None` and gives the eight
/// corners of that box.
#[must_use]
pub fn stone_corners_mm(stone: &PlacedStone, hull: Option<&DesignHull>) -> Vec<DVec3> {
    let centre = DVec3::from_array(stone.pose.center_mm);
    if let Some(hull) = hull {
        let [ax, ay, az] = stone.pose.axes.map(DVec3::from_array);
        let scale = stone.pose.mm_per_unit;
        return hull
            .vertices
            .iter()
            .map(|&[x, y, z]| centre + scale * (x * ax + y * ay + z * az))
            .collect();
    }
    let half = DVec3::from_array(stone.stone_size_mm) * 0.5;
    let mut corners = Vec::with_capacity(8);
    for sx in [-1.0, 1.0] {
        for sy in [-1.0, 1.0] {
            for sz in [-1.0, 1.0] {
                corners.push(centre + half * DVec3::new(sx, sy, sz));
            }
        }
    }
    corners
}

/// The `corners` argument of [`rough_with_locked_pieces`] for `locked`.
///
/// For each stone these are the corners of its design outline under its pose
/// ([`stone_corners_mm`]), taken from the entry of `hulls` with the stone's design id.
///
/// A stone whose design has no outline in `hulls` gets an empty list; on a mesh rough
/// [`rough_with_locked_pieces`] then refuses the lock ([`ShellFault::OutlineUnknown`]), as
/// guessing the stone's box would refuse stones that only the box reaches past a wall.
#[must_use]
pub fn locked_corners(locked: &[PlacedStone], hulls: &[DesignHull]) -> Vec<Vec<DVec3>> {
    locked
        .iter()
        .map(|stone| {
            hulls
                .iter()
                .find(|hull| hull.entry_id == stone.entry_id)
                .map_or_else(Vec::new, |hull| stone_corners_mm(stone, Some(hull)))
        })
        .collect()
}

/// Adds to `planes` the planes of the triangles of `mesh` that meet the solid they bound, each
/// with the side that holds `centre`, until none does (at most [`CLIP_ROUNDS`] rounds).
///
/// # Errors
///
/// [`LockError::Shell`] when a plane to add has a corner of `stone_vertices` on its air side
/// (more than [`STONE_TOLERANCE_MM`] past it): the wall passes through the stone.
fn clip_to_material(
    planes: &mut Vec<(DVec3, f64)>,
    mesh: &RoughMesh,
    centre: DVec3,
    stone_vertices: &[DVec3],
) -> Result<(), LockError> {
    let mut blockers = Vec::new();
    let mut known: Vec<(DVec3, f64)> = Vec::new();
    let mut rows = Vec::new();
    for _ in 0..CLIP_ROUNDS {
        mesh.polytope_blockers(planes, 0.0, &mut blockers);
        if blockers.is_empty() {
            return Ok(());
        }
        let Some((_, corners)) = measure_solid_with_vertices(planes) else {
            return Ok(());
        };
        let violation = |n: DVec3, d: f64| {
            corners
                .iter()
                .map(|corner| n.dot(*corner) - d)
                .fold(f64::NEG_INFINITY, f64::max)
        };
        let violations: Vec<f64> = blockers
            .iter()
            .map(|&t| {
                let (n, d) = mesh.triangle_plane(t);
                violation(n, d)
            })
            .collect();
        mesh.blocker_rows_scored(
            &blockers,
            &violations,
            &known,
            |n, d| n.dot(centre) <= d,
            &mut rows,
        );
        if rows.is_empty() {
            return Ok(());
        }
        for &(n, d) in &rows {
            if stone_vertices
                .iter()
                .any(|&vertex| n.dot(vertex) > d + STONE_TOLERANCE_MM)
            {
                return Err(LockError::Shell(ShellFault::WallThroughStone));
            }
            known.push((n, d));
            planes.push((n, d - SHELL_INSET_MM));
        }
    }
    Ok(())
}

/// `model` with the pieces of `locked` added as inclusions (margin 0), ready to plan on the
/// shaped path. With nothing locked the model is returned as it is.
///
/// A block, cylinder or pebble becomes the hull of its cut solid, moved so its bounding box
/// starts at the origin (see [`LockedRough::offset_mm`]). One with inclusions of its own keeps its
/// base, cuts and frame instead, and the pieces join those inclusions (offset zero). A hull keeps
/// its frame and cuts (offset zero).
///
/// # Errors
///
/// [`LockError`] when the rough cannot be measured, a piece is not a solid, or a piece does not
/// lie in the rough's material. [`LockError::Rough`] when an inclusion the rough already has no
/// longer fits it.
///
/// `corners[i]` are the corners of `locked[i]` in the rough frame (see [`stone_corners_mm`]). On a
/// rough that is a mesh, a piece is cut back to the material by the walls of the mesh; a wall that
/// would cut through the stone itself refuses the lock ([`ShellFault::WallThroughStone`]). On a
/// rough that is a mesh every stone needs its corners: an empty entry, or a list that ends before
/// `locked` does, refuses the lock ([`ShellFault::OutlineUnknown`]) instead of leaving the stone
/// unchecked. A block, cylinder or pebble with inclusions of its own is such a rough: its pieces
/// are cut back by the walls of its inclusions. A rough without a mesh (a convex one without
/// inclusions) has no walls to check and ignores `corners`.
pub fn rough_with_locked_pieces(
    model: &RoughModel,
    locked: &[PlacedStone],
    corners: &[Vec<DVec3>],
) -> Result<LockedRough, LockError> {
    if locked.is_empty() {
        return Ok(LockedRough {
            model: model.clone(),
            offset_mm: [0.0; 3],
        });
    }
    let halfspaces = model
        .halfspaces()
        .map_err(|error| LockError::Rough(RoughFault::Shape(error)))?;
    // A block, cylinder or pebble that has inclusions of its own keeps its base, its cuts and
    // its frame: the locked pieces join its inclusions. (Turned into a hull, a cut that slices
    // one of its inclusions would leave the shell through the hull's surface.)
    let own_mesh = if matches!(model.base, RoughBase::Hull { .. }) || model.inclusions.is_empty() {
        None
    } else {
        model
            .mesh_checked()
            .map_err(|error| LockError::Rough(RoughFault::Shape(error)))?
    };
    if let Some(mesh) = own_mesh {
        require_corners(locked, corners)?;
        let shells = clipped_shells(
            locked,
            &halfspaces,
            DVec3::ZERO,
            Some(mesh.as_ref()),
            corners,
        )?;
        let inclusions = model
            .inclusions
            .appended(shells)
            .map_err(|error| LockError::Shell(ShellFault::Hull(error)))?;
        let with_pieces = model.clone().with_inclusion_set(inclusions);
        with_pieces
            .check_inclusions()
            .map_err(|error| shell_error(&error, model.inclusions.len()))?;
        return Ok(LockedRough {
            model: with_pieces,
            offset_mm: [0.0; 3],
        });
    }
    let (base, cuts, offset) = if let RoughBase::Hull { .. } = model.base {
        (model.base, model.cuts.clone(), DVec3::ZERO)
    } else {
        let solid = model
            .solid()
            .map_err(|error| LockError::Rough(RoughFault::Shape(error)))?;
        let (_, rough_corners) = measure_solid_with_vertices(&solid.planes)
            .ok_or(LockError::Rough(RoughFault::NoVolume))?;
        let base = hull::import_hull(&rough_corners)
            .map_err(|error| LockError::Rough(RoughFault::Hull(error)))?;
        (base, Vec::new(), solid.bbox_min)
    };
    // A hull imported from a mesh has air between its convex outline and its surface: the
    // pieces are clipped to the material. A convex hull has no mesh.
    let mesh = if matches!(model.base, RoughBase::Hull { .. }) {
        model.mesh()
    } else {
        None
    };
    if mesh.is_some() {
        require_corners(locked, corners)?;
    }
    let shells = clipped_shells(locked, &halfspaces, offset, mesh.as_deref(), corners)?;
    let base = hull::add_inclusion_meshes(&base, &shells, 0.0)
        .map_err(|error| LockError::Shell(ShellFault::Hull(error)))?;
    Ok(LockedRough {
        model: RoughModel {
            base,
            cuts,
            inclusions: InclusionSet::EMPTY,
            orientation: model.orientation,
        },
        offset_mm: offset.to_array(),
    })
}

/// Refuses a lock when a stone has no corners ([`ShellFault::OutlineUnknown`]).
fn require_corners(locked: &[PlacedStone], corners: &[Vec<DVec3>]) -> Result<(), LockError> {
    let unknown = (0..locked.len()).find(|&i| corners.get(i).is_none_or(Vec::is_empty));
    unknown.map_or(Ok(()), |stone| {
        Err(LockError::Shell(ShellFault::OutlineUnknown { stone }))
    })
}

/// The shell of every locked piece, cut back to the material of `mesh` when there is one.
fn clipped_shells(
    locked: &[PlacedStone],
    halfspaces: &[(DVec3, f64)],
    offset: DVec3,
    mesh: Option<&RoughMesh>,
    corners: &[Vec<DVec3>],
) -> Result<Vec<RoughMesh>, LockError> {
    locked
        .iter()
        .enumerate()
        .map(|(i, stone)| {
            let own = corners.get(i).map_or(&[][..], Vec::as_slice);
            locked_shell_around(stone, halfspaces, offset.to_array(), mesh, own)
        })
        .collect()
}

/// Moves `layout` (planned on a [`LockedRough::model`]) back into the original frame: every
/// piece and pose centre by `offset_mm`.
pub fn restore_frame(layout: &mut RoughLayout, offset_mm: [f64; 3]) {
    for stone in &mut layout.stones {
        for (axis, shift) in offset_mm.iter().enumerate() {
            stone.piece_origin_mm[axis] += shift;
            stone.pose.center_mm[axis] += shift;
        }
    }
}
