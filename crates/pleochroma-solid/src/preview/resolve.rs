//! The request-kind `match` half of [`super::render_request`]: [`resolve_request_state`]
//! folds one [`RedrawRequest`] into the [`WorkerMemory`] and names what to draw.
//!
//! Every arm updates the memory first and then looks the stone up in the mesh cache once,
//! so the render step that follows only reads the memory and the cached mesh.

use super::{
    request::RedrawRequest,
    state::{PlanState, WorkerMemory, plan_supersedes},
    tables::FacetTables,
    types::{CameraPose, FacetOverlay, GearWheel, StoneGeometryBuf},
};
use crate::mesh_cache::{MeshCache, unbounded_sentence};
use pleochroma::geometry::{meet_solver::SolvedTier, stone_metrics::SolidStatus};
use pleochroma_cut_core::design::{
    Design,
    labelling::{DesignTierCodes, tier_in_sentence},
};
use std::sync::Arc;

/// The pose an overlay update draws at when no frame was ever drawn (never reached: an
/// update needs a drawn frame first).
const FALLBACK_POSE: CameraPose = CameraPose {
    roll: 0.0,
    pan: [0.0, 0.0],
    yaw: 0.0,
    pitch: 0.0,
    distance: 5.0,
};

/// What [`resolve_request_state`] resolves one request into. The style, the tables, the
/// dimming and the status are read from the memory.
pub(super) struct ResolvedFrame {
    /// The stone to draw.
    pub stone: Arc<StoneGeometryBuf>,
    /// The camera pose to draw at.
    pub camera: CameraPose,
    /// The raster size.
    pub size: (u32, u32),
    /// What the picture shows.
    pub view_mode: super::codes::ViewMode,
    /// The generation of the stone.
    pub generation: u64,
    /// The masts a planned frame solved; `None` for every other request.
    pub solved: Option<Vec<SolvedTier>>,
    /// Whether the stone closes. When it does not, the mesh drawn is the last closed one.
    pub closes: bool,
}

/// Folds `request` into `memory` and looks the stone up in `mesh_cache`.
///
/// Returns `None` when there is nothing to draw: a [`RedrawRequest::UpdateFacetOverlay`]
/// before the first frame, one numbered for another stone, or a planned frame of a
/// superseded generation ([`plan_supersedes`]), which leaves the memory untouched.
pub(super) fn resolve_request_state(
    memory: &mut WorkerMemory,
    mesh_cache: &mut MeshCache,
    request: RedrawRequest,
) -> Option<ResolvedFrame> {
    match request {
        RedrawRequest::Reproject {
            geometry,
            stone_generation,
            camera,
            size,
            view_mode,
            gear,
            view_serial,
            overlay,
            echo,
        } => {
            // A camera redraw of a stone older than the last planned frame must not replace
            // that newer stone or clear its facet tables: the redraw arrived after the plan
            // was taken for rendering. An echo of the planned generation is just as old: a
            // new cut of the same design has that generation too.
            let stale_stone = stone_generation != 0
                && (stone_generation < memory.generation
                    || (echo && stone_generation == memory.generation));
            let new_stone = !stale_stone && reproject_stone(memory, geometry, gear);
            memory.adopt_view(camera, size, view_mode, view_serial);
            let resolved = finish(memory, mesh_cache, None, new_stone)?;
            if let Some(overlay) = overlay {
                apply_overlay(memory, overlay, resolved.closes);
            }
            Some(resolved)
        }
        // No `Design`, no new camera/planes/size, just an id-keyed style tweak
        // re-rendered at whatever the pipeline last used.
        RedrawRequest::UpdateFacetOverlay(overlay) => {
            memory.size?;
            let resolved = finish(memory, mesh_cache, None, false)?;
            apply_overlay(memory, overlay, resolved.closes).then_some(resolved)
        }
        RedrawRequest::Planned(frame) => resolve_planned(memory, mesh_cache, *frame),
    }
}

/// The stone half of a [`RedrawRequest::Reproject`]: a different stone resets the memory
/// FIRST, then the gear is applied to the fresh memory. The same stone (within
/// [`super::state::SAME_STONE_EPSILON`]) keeps the remembered geometry, so the mesh is
/// not rebuilt for a plane that moved by one ULP. Returns whether the stone changed.
fn reproject_stone(
    memory: &mut WorkerMemory,
    geometry: Arc<StoneGeometryBuf>,
    gear: Option<GearWheel>,
) -> bool {
    // The preform count is part of the stone: the same planes with another count are another
    // mesh (a cut in a preform wall owns that face), so they are another stone.
    let new_stone = !memory.same_stone(&geometry)
        || memory
            .stone
            .as_deref()
            .is_none_or(|held| held.preform_plane_count != geometry.preform_plane_count);
    if new_stone {
        memory.reset_for_new_stone();
        memory.stone = Some(geometry);
    }
    if let Some(wheel) = gear {
        memory.diagram.gear_teeth = wheel.teeth;
        memory.diagram.gear_index_offset = wheel.index_offset;
        // The whole wheel of a stone that replaced another: its guides follow the symmetry.
        if let Some((symmetry_order, mirror)) = wheel.symmetry {
            memory.diagram.symmetry_order = symmetry_order;
            memory.diagram.mirror = mirror;
        }
    }
    new_stone
}

/// Match the overlay to the mesh actually drawn. Keep picks on a held-over mesh
/// separate from an open edit whose facet ids mean something else.
fn apply_overlay(memory: &mut WorkerMemory, overlay: FacetOverlay, closes: bool) -> bool {
    if !closes
        && let Some(closed) = &mut memory.closed
        && closed.tables.numbering() != memory.tables.numbering()
    {
        if !overlay.fits(&closed.tables) {
            return false;
        }
        closed.overlay = overlay;
        return true;
    }
    if !overlay.fits(&memory.tables) {
        return false;
    }
    overlay.write_to(&mut memory.style);
    true
}

/// The cache lookup every arm ends with: the stone of the memory against `mesh_cache`.
/// `note_closed` records the stone as the last closed one when it closes.
fn finish(
    memory: &mut WorkerMemory,
    mesh_cache: &mut MeshCache,
    solved: Option<Vec<SolvedTier>>,
    note_closed: bool,
) -> Option<ResolvedFrame> {
    let stone = Arc::clone(memory.stone.as_ref()?);
    memory.follow_theme();
    // Keep the marker's tooth count on the remembered style. Stamping it at draw
    // time would copy the style's vectors on every unchanged frame.
    if memory.diagram.gear_teeth != 0 {
        memory.style.gear_teeth = memory.diagram.gear_teeth;
    }
    let closes = mesh_cache.get_or_build_geometry(&stone).is_some();
    if closes && note_closed {
        memory.note_closed();
    }
    Some(ResolvedFrame {
        stone,
        camera: memory.camera.unwrap_or(FALLBACK_POSE),
        size: memory.size.unwrap_or((1, 1)),
        view_mode: memory.view_mode,
        generation: memory.generation,
        solved,
        closes,
    })
}

/// [`RedrawRequest::Planned`]'s half of [`resolve_request_state`]. Finishes what
/// [`super::build_planned_frame`] could not: whether the arrangement closes, and the
/// resulting status and dimming.
fn resolve_planned(
    memory: &mut WorkerMemory,
    mesh_cache: &mut MeshCache,
    frame: super::PlannedFrame,
) -> Option<ResolvedFrame> {
    // A frame of an older design never replaces a newer one, and never touches the memory.
    if !plan_supersedes(frame.generation, memory.generation) {
        return None;
    }
    let super::PlannedFrame {
        design,
        preform_plane_count,
        planes,
        tools,
        placements,
        mut style,
        tables,
        solved,
        unsolvable_status,
        held_over,
        camera,
        size,
        view_mode,
        view_serial,
        generation,
        enlarged_panel,
        visible_tiers,
        overlay,
    } = frame;
    // The hover, the clicked facet and the multi-selection survive a replan that keeps
    // the facet numbering: the same ids still name the same facets.
    if memory.stone.is_some() && memory.numbering() == tables.numbering() {
        style.hovered = memory.style.hovered;
        style.selected_facet = memory.style.selected_facet;
        style
            .multi_selected
            .clone_from(&memory.style.multi_selected);
    }
    memory.stone = Some(Arc::new(StoneGeometryBuf {
        tools,
        placements,
        ..StoneGeometryBuf::from_halfspaces(&planes).with_preform_planes(preform_plane_count)
    }));
    memory.style = style;
    memory.tables = tables;
    memory.visible_tiers = visible_tiers.map(Arc::new);
    memory.generation = generation;
    memory.adopt_view(camera, size, view_mode, view_serial);
    memory.diagram.gear_teeth = design.meta.gear_teeth_abs();
    memory.diagram.gear_index_offset = design.meta.gear_index_offset;
    memory.diagram.symmetry_order = design.meta.symmetry_order;
    memory.diagram.mirror = design.meta.mirror;
    memory.diagram.enlarged_panel = enlarged_panel;
    let resolved = finish(memory, mesh_cache, solved, true)?;
    // A highlight that was queued behind this frame (`RedrawRequest::coalesce`).
    if let Some(overlay) = overlay {
        apply_overlay(memory, overlay, resolved.closes);
    }
    // Both a missing anchor and a solid that never closes leave the viewport showing
    // geometry that is NOT what the design currently says, so both dim it; the status line
    // says why. The rough of an unsolvable design is not held over: it is drawn right.
    let unbounded = if resolved.closes {
        None
    } else {
        non_closed_status(mesh_cache, &design, &memory.tables)
    };
    memory.plan = PlanState {
        dimmed: held_over || !resolved.closes,
        status: unsolvable_status.or(unbounded),
    };
    Some(resolved)
}

/// The status of a stone that does not close, for every kind of failure: which tiers'
/// facets escape for an `Unbounded` arrangement, the cache's own wording for the others.
fn non_closed_status(
    mesh_cache: &MeshCache,
    design: &Design,
    tables: &FacetTables,
) -> Option<String> {
    let Some(status) = mesh_cache.status() else {
        // A stone that closed but cannot be numbered has no `SolidStatus`, only the message.
        let message = mesh_cache.status_message();
        return (!message.is_empty()).then_some(message);
    };
    match status {
        SolidStatus::Unbounded { escaping } => {
            let codes = design.tier_codes();
            let names: Vec<String> = escaping
                .iter()
                .map(|&plane_index| escaping_tier_label(design, &codes, tables, plane_index))
                .collect();
            Some(unbounded_sentence(&names))
        }
        _ => Some(mesh_cache.status_message()),
    }
}

/// The drawn arrangement's facet tables identify the owner, even on a partly cut stone.
/// Concave tiers follow flat tiers in the numbering. Unclaimed planes name the preform.
#[must_use]
pub(super) fn escaping_tier_label(
    design: &Design,
    codes: &DesignTierCodes,
    tables: &FacetTables,
    plane_index: usize,
) -> String {
    if let Some(tier) = tables.facet_tier.get(plane_index).copied().flatten() {
        return design.flat_tier_in_sentence_with(&codes.flat, tier);
    }
    let Some(index) = tables
        .facet_concave_tier
        .get(plane_index)
        .copied()
        .flatten()
    else {
        return "The preform".to_string();
    };
    let number = design.tiers.len().saturating_add(index).saturating_add(1);
    let shown = match design.concave_tiers.get(index) {
        Some(tier) if !tier.name.trim().is_empty() => tier.name.as_str(),
        Some(_) => codes
            .concave
            .get(index)
            .map_or("", |label| label.code.as_str()),
        None => "",
    };
    tier_in_sentence(number, shown)
}
