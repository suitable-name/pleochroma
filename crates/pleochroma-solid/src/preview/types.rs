//! The small, shared value types the frame pipeline is built from: the orbit
//! camera pose, the facet-overlay update payload, and the per-frame pick buffer.

use crate::diagram2d::DiagramLayout;
use glam::Vec3;
use std::sync::Arc;

/// The shared orbit camera, its independent image-plane roll and its pan.
///
/// See [`crate::raster`]'s module doc comment for why the solid view must use exactly
/// `pleochroma::optics::raytracer::Camera::new(yaw, pitch, distance, 42.0).with_roll(roll)
/// .with_pan(pan)`, the same call the path tracer uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    /// Orbit yaw, radians.
    pub yaw: f32,
    /// Orbit pitch, radians.
    pub pitch: f32,
    /// Clockwise image-plane roll, radians; leaves orbit and distance unchanged.
    pub roll: f32,
    /// Orbit distance, model units.
    pub distance: f32,
    /// Where the orbit centre sits in the picture, in image half-heights (x right, y up, in
    /// the picture's axes); `[0.0, 0.0]` is centred.
    pub pan: [f32; 2],
}

/// The index wheel of the stone a [`super::RedrawRequest::Reproject`] draws: what the
/// Diagram view needs besides the facet tables, since a `Reproject` has no `Design` to read
/// it from.
///
/// Teeth and index offset always travel; the schedule's symmetry order and mirror flag
/// travel when the sender knows them ([`Self::whole`]). A camera redraw of the stone on
/// screen knows only the first two ([`Self::teeth_only`]) and leaves the other two as the
/// memory holds them. A stone that replaces another (New, Load, Solve) must send the whole
/// wheel: its memory is reset, and the guides of the Diagram view follow the symmetry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GearWheel {
    /// The index wheel's tooth count.
    pub teeth: u32,
    /// The index wheel's offset in teeth.
    pub index_offset: f64,
    /// The schedule's rotational symmetry order and mirror flag, when known.
    pub symmetry: Option<(u32, bool)>,
}

impl GearWheel {
    /// A wheel of `teeth` and `index_offset` that leaves the symmetry as it was.
    #[must_use]
    pub const fn teeth_only(teeth: u32, index_offset: f64) -> Self {
        Self {
            teeth,
            index_offset,
            symmetry: None,
        }
    }

    /// The whole wheel: teeth, index offset, symmetry order and mirror flag.
    #[must_use]
    pub const fn whole(teeth: u32, index_offset: f64, symmetry_order: u32, mirror: bool) -> Self {
        Self {
            teeth,
            index_offset,
            symmetry: Some((symmetry_order, mirror)),
        }
    }
}

/// A facet-id-keyed highlight update.
///
/// Identifies one facet under the cursor, one facet a click resolved within
/// its tier, or lists every facet belonging to a multi-selected set of tiers.
///
/// Every field names facet ids directly rather than tier indices, so applying an
/// update never needs a `Design`/[`crate::facet_map::FacetMap`] -- the caller
/// already resolved the id(s) it wants highlighted (from a pick buffer, or from
/// `FacetMap::facets_of_tier` for each multi-selected tier). `Default` (every
/// field empty/`None`) clears every highlight.
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub struct FacetOverlay {
    /// The one facet under the cursor, or `None` when nothing is hovered.
    pub hovered: Option<u32>,
    /// The one facet a click identified within its (possibly multi-facet) tier
    /// selection, or `None`.
    pub selected_facet: Option<u32>,
    /// Every facet id belonging to a multi-selected tier; empty when nothing is
    /// multi-selected.
    pub multi_selected: Vec<u32>,
    /// Every facet id of the provisional (not yet committed) slice tier, outlined
    /// green and drawn above every other highlight; empty when there is none.
    pub provisional: Vec<u32>,
    /// Every facet id of a tier whose mast moved because of the drag in progress,
    /// outlined orange; empty when nothing is being dragged.
    pub moved: Vec<u32>,
    /// The facet numbering the ids above were read from
    /// ([`super::FacetTables::numbering`] of the frame the app looked at). `None` is an
    /// unstamped highlight, always applied; `Some` is applied only while the drawn stone
    /// numbers its facets the same way, so an id never outlines another stone's facet.
    pub numbering: Option<u64>,
}

impl FacetOverlay {
    /// Whether no facet is highlighted: every list empty and nothing hovered or clicked,
    /// whatever the [`Self::numbering`] stamp says.
    #[must_use]
    pub const fn is_clear(&self) -> bool {
        self.hovered.is_none()
            && self.selected_facet.is_none()
            && self.multi_selected.is_empty()
            && self.provisional.is_empty()
            && self.moved.is_empty()
    }

    /// Whether this highlight may be applied to a stone with `tables`: an unstamped one always
    /// ([`Self::numbering`]), a stamped one only when the stone numbers its facets the same
    /// way.
    #[must_use]
    pub fn fits(&self, tables: &super::FacetTables) -> bool {
        self.numbering
            .is_none_or(|stamped| stamped == tables.numbering())
    }
}

/// The geometry of the mesh one frame was drawn from, in the frame's own pick
/// coordinates -- what the direct-manipulation handles are placed and projected with.
///
/// `corner_points`, `corner_facets` and `facet_centroids` are built once per mesh
/// ([`crate::mesh_cache::CachedMesh`]) and shared by `Arc`, never rebuilt per frame;
/// `camera` and `size` are exactly the pose and pixel size the raster used, so a
/// point projected with `Camera::new(..).with_roll(roll).with_pan(pan)` at `size` lands on
/// the same pixel the pick buffer holds.
#[derive(Debug, Clone)]
pub struct FrameGeometry {
    /// Every distinct simplified-ring corner of the shown mesh (deduped within 1e-6).
    pub corner_points: Arc<Vec<Vec3>>,
    /// Sorted, unique facet ids incident on each [`Self::corner_points`] entry.
    /// These are the zero-based ids returned by [`PickBuffer::facet_at`] for the
    /// shown mesh, including when only the [`Self::visible_tiers`] are cut.
    pub corner_facets: Arc<Vec<Vec<u32>>>,
    /// Facet id -> mean of that facet's simplified ring, `None` for a facet with no
    /// ring; one entry per facet id the mesh was built from (the planes, then the tool facets).
    pub facet_centroids: Arc<Vec<Option<Vec3>>>,
    /// The shown mesh's bounding radius (the farthest vertex from the origin).
    pub bounding_radius: f64,
    /// The orbit pose the raster used for this frame.
    pub camera: CameraPose,
    /// The raster (= pick buffer) size in pixels the frame was drawn at.
    pub size: (u32, u32),
    /// The panel layout of the Diagram view (view mode 3) frame, in the same pixel
    /// space as [`Self::size`]; `None` in every other view mode and while the
    /// diagram could not be built. What the 2D drag handles are placed with.
    pub diagram: Option<Arc<DiagramLayout>>,
    /// Which flat tiers (indexed like `Design::tiers`) the shown planes contain when the
    /// stone is only partly cut (the Cut slider); `None` for the finished stone. The
    /// facet ids of this frame number the facets of exactly these tiers, so a map built
    /// for a pick or an outline must use the same set
    /// ([`crate::facet_map::FacetMap::from_design_cut`]).
    pub visible_tiers: Option<Arc<Vec<bool>>>,
}

/// The per-frame pick buffer lives in [`crate::pick`]; the old path keeps working.
pub use crate::pick::{PickBuffer, PickBufferError};
pub use crate::stone::StoneGeometryBuf;
