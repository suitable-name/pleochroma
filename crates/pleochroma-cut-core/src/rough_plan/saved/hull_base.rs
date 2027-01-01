//! The imported-mesh base in the plan file: its convex outline's corners, or, for a
//! non-convex rough, its closed triangle mesh, with the inclusions that were added to it.
//!
//! Also the inclusions of a block, cylinder or pebble, which the model keeps beside its base.

use super::dto::{MeshDto, RoughDto, SourceFrameDto};
use crate::rough_plan::{
    InclusionSet, MAX_MESH_TRIANGLES, RoughBase, import_hull, import_mesh,
    shape::hull::{
        self, HullError, MAX_INCLUSIONS, MeshParts, SourceFrame, import_mesh_with_inclusions,
    },
};
use glam::DVec3;

/// The most vertices a saved mesh may list: three per triangle the limit allows, far more than
/// a closed surface needs.
const MAX_MESH_VERTICES: usize = 3 * MAX_MESH_TRIANGLES;

/// The hull base the corners of `dto.hull` describe, or the mesh base `dto.mesh` does, with
/// the inclusions of `dto.inclusions` inside it.
///
/// # Errors
///
/// Returns the message for a corner list that is not a usable outline, for a mesh that is
/// too big, not a closed solid, or has an index outside its vertices, and for an inclusion
/// that does not fit in the mesh.
pub fn base_from_hull(dto: &RoughDto) -> Result<RoughBase, String> {
    if let Some(mesh) = &dto.mesh {
        return if dto.inclusions.is_empty() {
            base_from_mesh(mesh)
        } else {
            base_from_mesh_with_inclusions(mesh, &dto.inclusions, dto.source_frame)
        };
    }
    if !dto.inclusions.is_empty() {
        return Err("rough.inclusions needs rough.mesh, the mesh they lie in".to_owned());
    }
    if dto.hull.is_empty() {
        return Err("rough.hull lists no corners, and the rough has no rough.mesh".to_owned());
    }
    if dto.hull.len() > MAX_MESH_VERTICES {
        return Err(format!(
            "rough.hull has {} corners, more than the {MAX_MESH_VERTICES} a rough may have",
            dto.hull.len()
        ));
    }
    let corners: Vec<DVec3> = dto.hull.iter().map(|&c| DVec3::from_array(c)).collect();
    import_hull(&corners).map_err(|e| format!("rough.hull: {e}"))
}

/// Fails when `mesh`, found at `path`, lists more triangles or vertices than a rough may.
fn check_mesh_size(mesh: &MeshDto, path: &str) -> Result<(), String> {
    if mesh.triangles.len() > MAX_MESH_TRIANGLES {
        return Err(format!(
            "{path} has {} triangles, more than the {MAX_MESH_TRIANGLES} a rough may have",
            mesh.triangles.len()
        ));
    }
    if mesh.vertices.len() > MAX_MESH_VERTICES {
        return Err(format!(
            "{path} has {} vertices, more than the {MAX_MESH_VERTICES} a rough may have",
            mesh.vertices.len()
        ));
    }
    Ok(())
}

/// The points and triangles of `mesh`.
fn parts_of(mesh: &MeshDto) -> MeshParts {
    (
        mesh.vertices
            .iter()
            .map(|&c| DVec3::from_array(c))
            .collect(),
        mesh.triangles.clone(),
    )
}

/// The mesh base of `mesh`, imported the way a file is. A mesh that import would replace
/// by its hull is refused: a plan is only saved with a mesh the planner used.
fn base_from_mesh(mesh: &MeshDto) -> Result<RoughBase, String> {
    check_mesh_size(mesh, "rough.mesh")?;
    let (points, triangles) = parts_of(mesh);
    let (base, note) = import_mesh(&points, &triangles).map_err(|e| format!("rough.mesh: {e}"))?;
    if let Some(note) = note {
        return Err(format!("rough.mesh: {note}"));
    }
    match base {
        RoughBase::Hull { id, .. } if hull::mesh(id).is_some() => Ok(base),
        _ => Err(
            "rough.mesh: the mesh is convex (or has no faces), so it is not a \
                  non-convex rough; a plan is only saved with a mesh the planner kept"
                .to_owned(),
        ),
    }
}

/// The mesh base of `mesh` with `inclusions` inside it. The rough's own mesh may be convex
/// here: the inclusions make it a mesh rough.
fn base_from_mesh_with_inclusions(
    mesh: &MeshDto,
    inclusions: &[MeshDto],
    source: Option<SourceFrameDto>,
) -> Result<RoughBase, String> {
    if inclusions.len() > MAX_INCLUSIONS {
        return Err(format!(
            "rough.inclusions lists {} inclusions, more than the {MAX_INCLUSIONS} a rough may have",
            inclusions.len()
        ));
    }
    check_mesh_size(mesh, "rough.mesh")?;
    for (i, inclusion) in inclusions.iter().enumerate() {
        check_mesh_size(inclusion, &format!("rough.inclusions[{i}]"))?;
    }
    let source = source_frame(source)?;
    let (points, triangles) = parts_of(mesh);
    let parts: Vec<MeshParts> = inclusions.iter().map(parts_of).collect();
    import_mesh_with_inclusions(&points, &triangles, &parts, source).map_err(|error| match error {
        HullError::OuterUnusable(_) => format!("rough.mesh: {error}"),
        _ => format!("rough.inclusions: {error}"),
    })
}

/// Parse an explicit file-to-rough transform without perturbing normalized vertices.
///
/// # Errors
///
/// Returns a message when the scale is not positive or a number is not finite.
pub fn source_frame(source: Option<SourceFrameDto>) -> Result<Option<SourceFrame>, String> {
    source
        .map(|frame| {
            let offset = DVec3::from_array(frame.offset_mm);
            if frame.scale.is_finite() && frame.scale > 0.0 && offset.is_finite() {
                Ok(SourceFrame {
                    scale: frame.scale,
                    offset,
                })
            } else {
                Err("rough.source_frame must hold a positive scale and finite numbers".to_owned())
            }
        })
        .transpose()
}

/// The file form of a source frame.
#[must_use]
pub const fn frame_dto(frame: SourceFrame) -> SourceFrameDto {
    SourceFrameDto {
        scale: frame.scale,
        offset_mm: frame.offset.to_array(),
    }
}

/// The inclusions of a block, cylinder or pebble in `dto`: the grown shells of
/// `dto.inclusions`, in the frame of the uncut base.
///
/// The set is empty when the document lists none. Whether the shells fit the base is for the
/// caller to ask the model.
///
/// # Errors
///
/// Returns the message for a document that also carries a mesh, a hull or a source frame (they
/// belong to an imported mesh), for more inclusions than a rough may have, for a shell that is
/// too big, and for a shell that is not a usable closed solid.
pub fn set_from_dto(dto: &RoughDto) -> Result<InclusionSet, String> {
    if dto.inclusions.is_empty() {
        return Ok(InclusionSet::EMPTY);
    }
    if dto.mesh.is_some() || !dto.hull.is_empty() || dto.source_frame.is_some() {
        return Err(format!(
            "rough.inclusions of a {} lie in its own shape; rough.mesh, rough.hull and \
             rough.source_frame belong to an imported mesh",
            dto.base.trim().to_lowercase()
        ));
    }
    if dto.inclusions.len() > MAX_INCLUSIONS {
        return Err(format!(
            "rough.inclusions lists {} inclusions, more than the {MAX_INCLUSIONS} a rough may have",
            dto.inclusions.len()
        ));
    }
    for (i, inclusion) in dto.inclusions.iter().enumerate() {
        check_mesh_size(inclusion, &format!("rough.inclusions[{i}]"))?;
    }
    let parts: Vec<MeshParts> = dto.inclusions.iter().map(parts_of).collect();
    InclusionSet::from_parts(&parts).map_err(|error| format!("rough.inclusions: {error}"))
}

/// Writes the shells of `set` into `dto.inclusions`, as the model holds them (grown already).
/// An empty set leaves no inclusion tables in the file.
pub fn write_set(dto: &mut RoughDto, set: &InclusionSet) {
    dto.inclusions = set
        .to_parts()
        .into_iter()
        .map(|(points, triangles)| MeshDto {
            vertices: points.iter().map(|&p| unsigned(p)).collect(),
            triangles,
        })
        .collect();
}

/// `p` as written to a plan, with every zero unsigned: a hull corner can carry `-0.0`, which
/// reads back as `0.0`, so writing it as is would make a saved plan differ from its re-save.
fn unsigned(p: DVec3) -> [f64; 3] {
    (p + DVec3::ZERO).to_array()
}

/// Writes the mesh (or, for a convex hull, the corners) of `base` into `dto`, and the
/// inclusions of a mesh; false for any other base. The mesh written is the rough's own,
/// without its inclusions.
pub fn write_hull(dto: &mut RoughDto, base: &RoughBase) -> bool {
    let RoughBase::Hull { id, .. } = *base else {
        return false;
    };
    super::convert::base_word(base).clone_into(&mut dto.base);
    if let Some(mesh) = hull::mesh(id) {
        dto.mesh = Some(MeshDto {
            vertices: mesh.outer_vertices().iter().map(|&p| unsigned(p)).collect(),
            triangles: mesh.outer_triangles().to_vec(),
        });
        dto.inclusions = mesh
            .inclusions()
            .iter()
            .map(|body| MeshDto {
                vertices: body.vertices().iter().map(|&p| unsigned(p)).collect(),
                triangles: body.triangles().to_vec(),
            })
            .collect();
        dto.source_frame = hull::source_frame(id)
            .filter(|frame| *frame != SourceFrame::IDENTITY || !dto.inclusions.is_empty())
            .map(frame_dto);
        return true;
    }
    let Some(corners) = base.hull_corners() else {
        return false;
    };
    dto.hull = corners;
    dto.source_frame = hull::source_frame(id)
        .filter(|frame| *frame != SourceFrame::IDENTITY)
        .map(frame_dto);
    true
}
