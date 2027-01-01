//! Live geometry of the edited rough: its measurement, the centred mesh the view draws, the
//! inclusion layer beside it, and the volume a selected cut removes.
//!
//! A [`ReadoutRequest`] asks for the figures of a valid model; [`evaluate`] answers them with a
//! [`Readout`], reusing the mesh and measure of the readout it is given when that describes the
//! same model, so a request that only changes the selected cut, the material or the weighed
//! carat does not measure and mesh the same solid again. [`scaled_model`] is Fit to Weight's
//! scaling of a rough. Pure: no window, no session, no clock. The readout's texts are made from
//! its figures by the editor crate.

use std::{collections::BTreeMap, sync::Arc};

use glam::DVec3;
use pleochroma::geometry::stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh};

use super::{
    RoughBase, RoughMeasure, RoughModel, ShapeError,
    shape::{ClippedSurface, SurfaceCap},
};

/// What a readout evaluates.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ReadoutRequest {
    /// The model to evaluate.
    pub model: RoughModel,
    /// The material's specific gravity (0 when no material is picked).
    pub specific_gravity: f64,
    /// The weighed carat to check against.
    pub weighed_ct: Option<f64>,
    /// The cut whose removed volume is wanted.
    pub selected_cut: Option<usize>,
}

impl ReadoutRequest {
    /// Whether `other` asks for the same evaluation.
    #[must_use]
    pub fn same_inputs(&self, other: &Self) -> bool {
        self.model == other.model
            && self.specific_gravity.to_bits() == other.specific_gravity.to_bits()
            && self.weighed_ct.map(f64::to_bits) == other.weighed_ct.map(f64::to_bits)
            && self.selected_cut == other.selected_cut
    }
}

/// A finished evaluation of a valid model: its geometry and the figures the texts are made
/// from.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Readout {
    /// The model the figures belong to.
    pub model: RoughModel,
    /// The measured solid.
    pub measure: RoughMeasure,
    /// The solid's mesh in the centred frame (bounding-box centre at the origin, mm). The
    /// same allocation is handed on for every request that only changes what is shown
    /// about the model, so the view can tell an unchanged solid by identity.
    pub mesh: Arc<SolidMesh>,
    /// The inclusion shells, clipped by the cuts, in the same centred frame: a layer of its
    /// own that the view draws see-through over the rough and never picks (empty without
    /// inclusions).
    pub inclusions: Arc<SolidMesh>,
    /// The cut the request asked about (the row the removed volume belongs to).
    pub selected_cut: Option<usize>,
    /// Volume the `selected_cut` removes, in mm^3.
    pub removed_mm3: Option<f64>,
    /// The material's specific gravity the request asked with (for the removed-volume text).
    pub specific_gravity: f64,
    /// The last removed-volume answer, with the cut it was asked for.
    removed: Option<(usize, Option<f64>)>,
}

/// Evaluates `request`, reusing the mesh and measure of `reuse` when it describes the same
/// model, and the removed volume it remembers for the same cut.
///
/// # Errors
///
/// Returns why the model is invalid (see [`ShapeError`]).
pub fn evaluate(request: &ReadoutRequest, reuse: Option<&Readout>) -> Result<Readout, ShapeError> {
    let reused = reuse.filter(|kept| kept.model == request.model);
    let (measure, mesh, inclusions, previous) = if let Some(kept) = reused {
        (
            kept.measure,
            Arc::clone(&kept.mesh),
            Arc::clone(&kept.inclusions),
            kept.removed,
        )
    } else {
        let planes = request.model.halfspaces()?;
        let measure = request.model.measure_with_halfspaces(&planes)?;
        let mesh = Arc::new(mesh_of_model(&request.model, &planes)?);
        let inclusions = Arc::new(inclusion_layer(&request.model, &planes));
        (measure, mesh, inclusions, None)
    };
    let (removed, removed_mm3) = request.selected_cut.map_or((None, None), |index| {
        if let Some((asked, value)) = previous.filter(|&(asked, _)| asked == index) {
            (Some((asked, value)), value)
        } else {
            let value = removed_volume(&request.model, index, measure.volume_mm3);
            (Some((index, value)), value)
        }
    });
    Ok(Readout {
        model: request.model.clone(),
        measure,
        mesh,
        inclusions,
        selected_cut: request.selected_cut,
        removed_mm3,
        specific_gravity: request.specific_gravity,
        removed,
    })
}

/// `model` with every length multiplied by `factor`, when the planner takes it.
///
/// Scaling a mesh rough rebuilds its mesh and registers its hull again, and scaling
/// inclusions rebuilds their shells, so this is the slow part of Fit to Weight. Inclusions
/// scale with the rough, so a shell that was inside the material stays inside.
///
/// # Errors
///
/// Returns the message for a scaled rough that is too large (or not positive), and for one
/// whose mesh or inclusions cannot be scaled (a factor that is not a positive number, or a
/// shell that would collapse).
pub fn scaled_model(model: &RoughModel, factor: f64) -> Result<RoughModel, String> {
    let scaled = model
        .try_scaled(factor)
        .ok_or_else(|| "the rough or its inclusions cannot be scaled by that factor".to_owned())?;
    scaled.base.validate().map_err(|e| e.to_string())?;
    Ok(scaled)
}

/// The mesh that the planes `planes` bound, translated so `centre` is the origin. The
/// mesh's facet ids index `planes`.
///
/// # Errors
///
/// Returns [`ShapeError::Incomplete`] when reconstruction stops before publication, or
/// [`ShapeError::NothingLeft`] when the planes do not close into a solid.
fn mesh_of_planes(planes: &[(DVec3, f64)], centre: DVec3) -> Result<SolidMesh, ShapeError> {
    let centred: Vec<(DVec3, f64)> = planes
        .iter()
        .map(|&(normal, offset)| (normal, offset - normal.dot(centre)))
        .collect();
    mesh_from_status(build_solid_mesh(&centred))
}

fn mesh_from_status(status: SolidStatus) -> Result<SolidMesh, ShapeError> {
    match status {
        SolidStatus::Closed(mesh) => Ok(mesh),
        SolidStatus::Incomplete { reason } => Err(ShapeError::Incomplete(reason)),
        SolidStatus::Unbounded { .. } | SolidStatus::Degenerate { .. } => {
            Err(ShapeError::NothingLeft)
        }
    }
}

/// The sharpest crease between two triangles of one surface that is still drawn as flat
/// shading: a crease with a larger angle than this gets an edge line (in degrees).
const CREASE_DEGREES: f64 = 30.0;

/// The sharpest crease between two triangles of one shell that is still drawn without an
/// edge line (in degrees). A shell is faceted by construction, so this only hides the seams
/// of a flat run: the diagonal of a box face.
const INCLUSION_CREASE_DEGREES: f64 = 12.0;

/// A point as a hashable grid cell, for matching the corners of triangles that were
/// clipped one at a time. The cell is `1e-6` of the mesh's size.
fn corner_key(point: DVec3, cell: f64) -> [i64; 3] {
    // The conversion saturates, and cells are 1e-6 of the mesh size.
    (point / cell).round().as_i64vec3().to_array()
}

/// The mesh of a non-convex rough clipped by its cuts, with `centre` moved to the origin.
///
/// The rough's own triangles are facet `0` and each cap is `base_facets + cut`, so
/// `ModelScene::cut_of_facet` maps a cut's face back to its cut. One ring per triangle;
/// `piece_normals` gives each its own normal, and `edge_visible` draws an edge where two
/// surface triangles meet at more than `crease_degrees` (the rough itself uses
/// [`CREASE_DEGREES`], the inclusion layer its own, sharper one) and wherever a cap meets
/// another face, and hides the seams of a flat run of triangles.
///
/// # Errors
///
/// Returns [`ShapeError::NothingLeft`] when the cuts leave no surface.
fn mesh_of_surface(
    surface: &ClippedSurface,
    base_facets: usize,
    centre: DVec3,
    crease_degrees: f64,
) -> Result<SolidMesh, ShapeError> {
    // (facet id, normal, corners) per triangle, in a fixed order: surface, then caps.
    let mut pieces: Vec<(usize, DVec3, [DVec3; 3])> = Vec::new();
    for &[a, b, c] in &surface.triangles {
        let normal = (b - a).cross(c - a).normalize_or_zero();
        if normal != DVec3::ZERO {
            pieces.push((0, normal, [a - centre, b - centre, c - centre]));
        }
    }
    for SurfaceCap {
        cut,
        normal,
        triangles,
    } in &surface.caps
    {
        for &[a, b, c] in triangles {
            pieces.push((
                base_facets + cut,
                *normal,
                [a - centre, b - centre, c - centre],
            ));
        }
    }
    if pieces.is_empty() {
        return Err(ShapeError::NothingLeft);
    }

    let (mut low, mut high) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
    for (_, _, corners) in &pieces {
        for &p in corners {
            low = low.min(p);
            high = high.max(p);
        }
    }
    let cell = ((high - low).length() * 1e-6).max(1e-12);

    // Which pieces meet along every edge (an edge is its two corners' cells, ordered).
    let mut edges: BTreeMap<([i64; 3], [i64; 3]), Vec<usize>> = BTreeMap::new();
    let edge_key = |corners: &[DVec3; 3], side: usize| {
        let from = corner_key(corners[side], cell);
        let to = corner_key(corners[(side + 1) % 3], cell);
        (from.min(to), from.max(to))
    };
    for (index, (_, _, corners)) in pieces.iter().enumerate() {
        for side in 0..3 {
            edges
                .entry(edge_key(corners, side))
                .or_default()
                .push(index);
        }
    }
    let crease = crease_degrees.to_radians().cos();
    let edge_drawn = |index: usize, side: usize| {
        let (id, normal, corners) = &pieces[index];
        match edges[&edge_key(corners, side)].as_slice() {
            [first, second] => {
                let other = if *first == index { *second } else { *first };
                let (other_id, other_normal, _) = &pieces[other];
                // Two triangles of one cap never draw their seam; other pairs draw a
                // cap boundary, and the rough's own triangles a sharp crease.
                id != other_id || (*id == 0 && normal.dot(*other_normal) < crease)
            }
            // An edge of one triangle or of three: not a flat run, so show it.
            _ => true,
        }
    };

    let mut mesh = SolidMesh::default();
    let mut piece_normals = Vec::with_capacity(pieces.len());
    let mut visible = Vec::with_capacity(pieces.len());
    for (index, (id, normal, corners)) in pieces.iter().enumerate() {
        let first = u32::try_from(mesh.positions.len()).map_err(|_| ShapeError::NothingLeft)?;
        for &corner in corners {
            mesh.positions.push(corner);
            mesh.normals.push(*normal);
            mesh.facet_id.push(*id);
        }
        mesh.indices.extend([first, first + 1, first + 2]);
        mesh.rings.push((*id, corners.to_vec()));
        piece_normals.push(*normal);
        visible.push((0..3).map(|side| edge_drawn(index, side)).collect());
    }
    mesh.piece_normals = Some(piece_normals);
    mesh.edge_visible = Some(visible);
    Ok(mesh)
}

/// The mesh of `model` whose halfspaces are `planes`, centred on the base's bounding-box
/// centre. A convex rough is the mesh its planes bound (facet ids index `planes`); a
/// non-convex one is its own clipped surface (see [`mesh_of_surface`]). A block, cylinder
/// or pebble is always drawn from its planes, inclusions or not: its mesh IS the polytope
/// of those planes, and the plane ids are what Face from View and the hover pick by. The
/// inclusion shells are not part of this mesh for an analytic rough; they are their own
/// drawing layer (see [`inclusion_layer`]).
///
/// # Errors
///
/// Returns why the model is invalid, or [`ShapeError::NothingLeft`] when nothing is left.
fn mesh_of_model(model: &RoughModel, planes: &[(DVec3, f64)]) -> Result<SolidMesh, ShapeError> {
    let centre = model.base.bounding_box_centre();
    let Some(rough) = model
        .mesh()
        .filter(|_| matches!(model.base, RoughBase::Hull { .. }))
    else {
        return mesh_of_planes(planes, centre);
    };
    let base_facets = model.base.to_halfspaces(false)?.len();
    let cuts = planes.get(base_facets..).unwrap_or_default();
    mesh_of_surface(
        &rough.clipped_surface(cuts),
        base_facets,
        centre,
        CREASE_DEGREES,
    )
}

/// The model's planes translated so the base's bounding-box centre is the origin, and the mesh
/// they bound.
///
/// The mesh's facet ids index the model's halfspaces: the base's planes first, then one per cut.
/// A non-convex rough's surface is facet `0` and its caps keep the ids of their cuts.
///
/// # Errors
///
/// Returns why the model is invalid, or [`ShapeError::NothingLeft`] when the planes do not
/// close into a solid.
pub fn centred_mesh(model: &RoughModel) -> Result<SolidMesh, ShapeError> {
    let planes = model.halfspaces()?;
    mesh_of_model(model, &planes)
}

/// The inclusion layer of `model` in the same centred frame as [`centred_mesh`]'s mesh (the
/// shells clipped by the cuts; empty without inclusions), for the tests of the view.
///
/// # Errors
///
/// Returns why the model is invalid.
pub fn centred_inclusion_layer(model: &RoughModel) -> Result<SolidMesh, ShapeError> {
    let planes = model.halfspaces()?;
    Ok(inclusion_layer(model, &planes))
}

/// Appends `part` (a mesh built by [`mesh_of_surface`], so it has per-ring normals and edge
/// flags) to `into`.
fn append(into: &mut SolidMesh, part: SolidMesh) {
    let Ok(offset) = u32::try_from(into.positions.len()) else {
        return;
    };
    into.positions.extend(part.positions);
    into.normals.extend(part.normals);
    into.facet_id.extend(part.facet_id);
    into.indices
        .extend(part.indices.iter().map(|&i| i + offset));
    into.rings.extend(part.rings);
    into.piece_normals
        .get_or_insert_with(Vec::new)
        .extend(part.piece_normals.unwrap_or_default());
    into.edge_visible
        .get_or_insert_with(Vec::new)
        .extend(part.edge_visible.unwrap_or_default());
}

/// The inclusion shells of `model`, clipped by its cuts, in the centred frame (the
/// bounding-box centre of the base at the origin, mm) of [`centred_mesh`]. Every triangle of
/// a shell is one ring with its own normal; the cut planes close a shell they slice. Empty
/// when the rough has no inclusions, or a cut takes them all away.
///
/// The facet ids of the layer mean nothing (the layer is never picked); `planes` are the
/// model's halfspaces, the base's first and then one per cut.
#[must_use]
fn inclusion_layer(model: &RoughModel, planes: &[(DVec3, f64)]) -> SolidMesh {
    let Some(rough) = model.mesh().filter(|rough| rough.inclusion_count() > 0) else {
        return SolidMesh::default();
    };
    let Ok(base) = model.base.to_halfspaces(false) else {
        return SolidMesh::default();
    };
    let cuts = planes.get(base.len()..).unwrap_or_default();
    let centre = model.base.bounding_box_centre();
    let mut layer = SolidMesh::default();
    for shell in rough.inclusions() {
        // A shell that the cuts take away entirely has no surface left: nothing to draw.
        if let Ok(part) = mesh_of_surface(
            &shell.clipped_surface(cuts),
            base.len(),
            centre,
            INCLUSION_CREASE_DEGREES,
        ) {
            append(&mut layer, part);
        }
    }
    layer
}

/// The volume cut `index` removes: the model's volume without it minus with it.
fn removed_volume(model: &RoughModel, index: usize, volume_mm3: f64) -> Option<f64> {
    if index >= model.cuts.len() {
        return None;
    }
    let mut without = model.clone();
    without.cuts.remove(index);
    let full = without.measure().ok()?;
    Some((full.volume_mm3 - volume_mm3).max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rough_plan::{
        BoxFace, PrimitivePose, PrimitiveShape, RoughCut, import_mesh,
        mesh_io::{fixtures::C_SHAPE_OBJ, parse_obj_mesh},
        primitive_mesh,
    };
    use pleochroma::geometry::stone_metrics::SolidIncompleteReason;

    fn request(model: RoughModel) -> ReadoutRequest {
        ReadoutRequest {
            model,
            specific_gravity: 2.65,
            weighed_ct: None,
            selected_cut: None,
        }
    }

    fn block() -> RoughModel {
        RoughModel::new(
            RoughBase::Block {
                x_mm: 10.0,
                y_mm: 8.0,
                z_mm: 6.0,
            },
            Vec::new(),
        )
    }

    /// The block with a corner cut of setbacks 4, 6 and 3 mm, which removes a tetrahedron of
    /// 4 * 6 * 3 / 6 = 12 mm^3.
    fn cornered_block() -> RoughModel {
        let mut model = block();
        model.cuts.push(RoughCut::Corner {
            faces: [BoxFace::Top, BoxFace::Front, BoxFace::Right],
            setbacks_mm: [4.0, 6.0, 3.0],
        });
        model
    }

    /// The base of the OBJ text `obj`, imported as a mesh; panics on a note or an error.
    fn mesh_base(obj: &str) -> RoughBase {
        let (points, triangles) = parse_obj_mesh(obj).expect("the fixture parses");
        let (base, note) = import_mesh(&points, &triangles).expect("the fixture imports");
        assert_eq!(note, None);
        base
    }

    /// `model` with a 2 mm box inclusion centred at `centre` (the rough's frame, mm).
    fn with_box_at(model: &RoughModel, centre: [f64; 3]) -> RoughModel {
        let inclusion = primitive_mesh(
            PrimitiveShape::Box { size_mm: [2.0; 3] },
            PrimitivePose::at(centre),
        )
        .expect("a box");
        model
            .with_inclusions_added(&[inclusion], 0.0)
            .expect("the inclusion fits")
    }

    fn layer_of(model: &RoughModel) -> SolidMesh {
        let planes = model.halfspaces().expect("valid model");
        inclusion_layer(model, &planes)
    }

    /// The lowest and highest corner of every ring of `mesh`.
    fn bounds(mesh: &SolidMesh) -> (DVec3, DVec3) {
        let mut low = DVec3::splat(f64::INFINITY);
        let mut high = DVec3::splat(f64::NEG_INFINITY);
        for (_, ring) in &mesh.rings {
            for &p in ring {
                low = low.min(p);
                high = high.max(p);
            }
        }
        (low, high)
    }

    #[test]
    fn a_block_readout_has_its_volume() {
        let model = RoughModel::new(
            RoughBase::Block {
                x_mm: 10.0,
                y_mm: 10.0,
                z_mm: 10.0,
            },
            Vec::new(),
        );
        let readout = evaluate(&request(model), None).expect("a valid block");
        assert!(
            (readout.measure.volume_mm3 - 1000.0).abs() < 1e-9,
            "{}",
            readout.measure.volume_mm3
        );
    }

    #[test]
    fn a_plain_block_has_its_box_volume_and_a_centred_mesh() {
        let readout = evaluate(&request(block()), None).expect("a plain block is valid");
        assert!((readout.measure.volume_mm3 - 480.0).abs() < 1e-6);
        assert!(
            (readout.specific_gravity - 2.65).abs() < 1e-12,
            "the gravity is carried for the removed-volume text"
        );
        let mut low = DVec3::splat(f64::INFINITY);
        let mut high = DVec3::splat(f64::NEG_INFINITY);
        for &p in &readout.mesh.positions {
            low = low.min(p);
            high = high.max(p);
        }
        assert!((low + high).length() < 1e-9, "the box center is the origin");
        assert!((high - low - DVec3::new(10.0, 8.0, 6.0)).length() < 1e-9);
    }

    #[test]
    fn a_block_with_an_inclusion_is_drawn_from_its_planes_like_one_without() {
        let with = with_box_at(&block(), [5.0, 4.0, 3.0]);
        assert!(with.mesh().is_some(), "the model has a derived mesh");
        let plain = centred_mesh(&block()).expect("valid");
        let drawn = centred_mesh(&with).expect("valid");
        // Face from View and the hover pick the face by its plane id: the six faces keep theirs,
        // and nothing is drawn as the single id 0 of a mesh rough's surface.
        assert_eq!(drawn.facet_id, plain.facet_id);
        assert_eq!(drawn.rings.len(), plain.rings.len());
        assert!(drawn.piece_normals.is_none());
    }

    /// The C-shaped mesh rough (a 20 mm cube with a 10 x 10 x 20 mm notch in its `+x`
    /// face) with its top 2 mm sawn off by a face cut.
    fn cut_c_shape() -> RoughModel {
        RoughModel::new(
            mesh_base(C_SHAPE_OBJ),
            vec![RoughCut::Face {
                normal: [0.0, 1.0, 0.0],
                depth_mm: 2.0,
            }],
        )
    }

    #[test]
    fn a_mesh_rough_is_drawn_from_its_clipped_surface_with_cut_faces_by_cut() {
        let model = cut_c_shape();
        let readout = evaluate(&request(model), None).expect("a valid mesh rough");
        // The mesh volume, less the 20 x 2 x 20 mm slab: the notch is not in the slab.
        assert!(
            (readout.measure.volume_mm3 - 5200.0).abs() < 1e-6,
            "{}",
            readout.measure.volume_mm3
        );
        let mesh = &readout.mesh;
        let pieces = mesh.piece_normals.as_ref().expect("one normal per ring");
        let visible = mesh.edge_visible.as_ref().expect("one flag list per ring");
        assert_eq!(pieces.len(), mesh.rings.len());
        assert_eq!(visible.len(), mesh.rings.len());
        assert!(visible.iter().all(|flags| flags.len() == 3));
        // The cube has six hull planes, so the cut's face is facet 6 and faces +y; every
        // other triangle is the surface, facet 0.
        let cap: Vec<usize> = (0..mesh.rings.len())
            .filter(|&i| mesh.rings[i].0 == 6)
            .collect();
        assert!(!cap.is_empty(), "the cut leaves a face");
        assert!(cap.iter().all(|&i| (pieces[i] - DVec3::Y).length() < 1e-9));
        assert!(
            mesh.rings.iter().all(|(id, _)| *id == 0 || *id == 6),
            "ids: {:?}",
            mesh.rings
                .iter()
                .map(|(id, _)| *id)
                .collect::<std::collections::BTreeSet<_>>()
        );
        // Flat runs hide their seams; creases and cap boundaries are drawn.
        let drawn = visible.iter().flatten().filter(|&&d| d).count();
        let hidden = visible.iter().flatten().filter(|&&d| !d).count();
        assert!(drawn > 0 && hidden > 0, "drawn {drawn}, hidden {hidden}");
        // The notch's back wall is in the mesh: x = 10 in the rough frame, 0 centred, over
        // 5 < y < 15 (-5 < y < 5 centred).
        assert!(mesh.rings.iter().any(|(id, ring)| {
            *id == 0
                && ring
                    .iter()
                    .all(|p| p.x.abs() < 1e-9 && p.y.abs() < 5.0 + 1e-9)
        }));
    }

    #[test]
    fn the_selected_cut_reports_the_volume_it_removes() {
        let mut ask = request(cornered_block());
        ask.selected_cut = Some(0);
        let readout = evaluate(&ask, None).expect("valid corner cut");
        assert!((readout.measure.volume_mm3 - 468.0).abs() < 1e-6);
        let removed = readout.removed_mm3.expect("the selected cut has a volume");
        assert!((removed - 12.0).abs() < 1e-6, "removed {removed}");
        assert_eq!(readout.selected_cut, Some(0), "the result names its cut");

        ask.selected_cut = Some(5);
        assert!(
            evaluate(&ask, None)
                .expect("still valid")
                .removed_mm3
                .is_none()
        );
        ask.selected_cut = None;
        let readout = evaluate(&ask, None).expect("still valid");
        assert!(readout.removed_mm3.is_none());
        assert_eq!(readout.selected_cut, None);
    }

    #[test]
    fn a_request_that_only_changes_the_cut_reuses_the_mesh_and_measure() {
        let first = request(cornered_block());
        let first_readout = evaluate(&first, None).expect("valid");
        assert!(first_readout.removed_mm3.is_none());

        let mut second = first;
        second.selected_cut = Some(0);
        let second_readout = evaluate(&second, Some(&first_readout)).expect("valid");
        assert!(
            Arc::ptr_eq(&first_readout.mesh, &second_readout.mesh),
            "the same model keeps its mesh"
        );
        assert_eq!(first_readout.measure, second_readout.measure);
        let removed = second_readout.removed_mm3.expect("the cut has a volume");
        assert!((removed - 12.0).abs() < 1e-6, "removed {removed}");

        // The figure is remembered with the cut it was measured for.
        assert_eq!(
            second_readout.removed,
            Some((0, second_readout.removed_mm3))
        );

        // A different model measures and meshes afresh.
        let mut third = second;
        third.model = block();
        third.selected_cut = None;
        let third_readout = evaluate(&third, Some(&second_readout)).expect("valid");
        assert!(!Arc::ptr_eq(&second_readout.mesh, &third_readout.mesh));
        assert!((third_readout.measure.volume_mm3 - 480.0).abs() < 1e-6);
    }

    #[test]
    fn readout_requests_differing_in_a_shown_value_are_not_the_same_inputs() {
        let a = request(block());
        assert!(a.same_inputs(&a));
        let mut b = a.clone();
        b.selected_cut = Some(0);
        assert!(!a.same_inputs(&b));
        let mut c = a.clone();
        c.weighed_ct = Some(1.0);
        assert!(!a.same_inputs(&c));
        let mut d = a.clone();
        d.specific_gravity = 3.5;
        assert!(!a.same_inputs(&d));
    }

    #[test]
    fn incomplete_reconstruction_leaves_no_mesh_and_keeps_its_reason() {
        let reason = SolidIncompleteReason::ResourceLimit;
        let error = mesh_from_status(SolidStatus::Incomplete { reason })
            .expect_err("incomplete reconstruction must not publish a mesh");
        assert_eq!(error, ShapeError::Incomplete(reason));
    }

    #[test]
    fn a_rough_without_inclusions_has_no_layer() {
        assert_eq!(layer_of(&block()).rings, [] as [(usize, Vec<DVec3>); 0]);
    }

    #[test]
    fn the_layer_is_exactly_the_shells_of_the_inclusions_in_the_centred_frame() {
        let model = with_box_at(&block(), [5.0, 4.0, 3.0]);
        let layer = layer_of(&model);
        let rough = model.mesh().expect("the derived mesh");
        assert_eq!(rough.inclusion_count(), 1);
        // One ring per triangle of the shell, each a triangle.
        assert_eq!(layer.rings.len(), rough.inclusions()[0].triangles().len());
        assert!(layer.rings.iter().all(|(_, ring)| ring.len() == 3));
        assert_eq!(
            layer.piece_normals.as_ref().map(Vec::len),
            Some(layer.rings.len())
        );
        let flags = layer.edge_visible.as_ref().expect("edge flags");
        assert_eq!(flags.len(), layer.rings.len());
        // The 2 mm box sits on the block's centre, which is the origin of the centred frame.
        let (low, high) = bounds(&layer);
        assert!((low + DVec3::ONE).length() < 1e-9, "{low:?}");
        assert!((high - DVec3::ONE).length() < 1e-9, "{high:?}");
        // The six flat faces are two triangles each: their seams are not drawn (12 flags, two
        // per seam), the twelve box edges are.
        let hidden = flags.iter().flatten().filter(|&&drawn| !drawn).count();
        assert_eq!(hidden, 12);
    }

    #[test]
    fn the_rough_itself_does_not_draw_the_shells_and_keeps_its_plane_ids() {
        let plain = centred_mesh(&block()).expect("valid");
        let with = centred_mesh(&with_box_at(&block(), [5.0, 4.0, 3.0])).expect("valid");
        assert_eq!(with.facet_id, plain.facet_id);
        assert_eq!(with.rings.len(), plain.rings.len());
        assert!(with.rings.len() == 6 && with.facet_id.iter().all(|&id| id < 6));
    }

    #[test]
    fn the_readout_hands_the_layer_on_beside_the_mesh() {
        let ask = request(with_box_at(&block(), [5.0, 4.0, 3.0]));
        let readout = evaluate(&ask, None).expect("a valid model");
        assert_eq!(readout.inclusions.rings.len(), 12);
        assert_eq!(
            readout.mesh.rings.len(),
            6,
            "the shells are not in the rough"
        );
        let plain = ReadoutRequest {
            model: block(),
            ..ask
        };
        let readout = evaluate(&plain, None).expect("valid");
        assert_eq!(readout.inclusions.rings, [] as [(usize, Vec<DVec3>); 0]);
    }

    #[test]
    fn a_cut_through_a_shell_clips_it_and_closes_it_with_the_cut_face() {
        // The box inclusion spans z 2..4 mm; the face cut keeps z <= 3 mm.
        let mut model = with_box_at(&block(), [5.0, 4.0, 3.0]);
        model.cuts.push(RoughCut::Face {
            normal: [0.0, 0.0, 1.0],
            depth_mm: 3.0,
        });
        let layer = layer_of(&model);
        let (low, high) = bounds(&layer);
        assert!((low.z + 1.0).abs() < 1e-9, "{low:?}");
        assert!(high.z.abs() < 1e-9, "the shell ends at the cut: {high:?}");
        let normals = layer.piece_normals.as_ref().expect("normals");
        assert!(
            normals.iter().any(|n| (*n - DVec3::Z).length() < 1e-9),
            "the cut closes the shell with a +z face"
        );
    }

    #[test]
    fn a_cut_that_takes_a_shell_away_leaves_no_layer() {
        // The cut keeps z <= 1 mm; the shell spans z 2..4 mm.
        let mut model = with_box_at(&block(), [5.0, 4.0, 3.0]);
        model.cuts.push(RoughCut::Face {
            normal: [0.0, 0.0, 1.0],
            depth_mm: 5.0,
        });
        assert_eq!(layer_of(&model).rings, [] as [(usize, Vec<DVec3>); 0]);
    }

    #[test]
    fn an_imported_mesh_rough_gets_the_same_layer() {
        let plain = RoughModel::new(mesh_base(C_SHAPE_OBJ), Vec::new());
        assert_eq!(layer_of(&plain).rings, [] as [(usize, Vec<DVec3>); 0]);
        // x 3..5 mm is well inside the cube, away from the notch in its +x face.
        let model = with_box_at(&plain, [4.0, 10.0, 10.0]);
        let layer = layer_of(&model);
        assert_eq!(layer.rings.len(), 12);
        let (low, high) = bounds(&layer);
        assert!(
            (high - low - DVec3::splat(2.0)).length() < 1e-9,
            "{low:?} {high:?}"
        );
    }
}
