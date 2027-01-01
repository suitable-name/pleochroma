//! Tests for the Diagram view's index handle on a facet that turns nothing.

use super::*;
use glam::Vec3;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::ConstraintTier;
use pleochroma_solid::diagram2d::{DiagramLayout, PanelKind, PanelLayout};

const TEETH: u32 = 96;

fn tier(angle_deg: f64, indices: &[f64]) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: "T".to_string(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

fn panel(kind: PanelKind, index: i32) -> PanelLayout {
    PanelLayout {
        kind,
        center_x: 240.0_f32.mul_add(index as f32, 120.0),
        center_y: 190.0,
        scale: 100.0,
        wheel_radius_px: 100.0,
        clip: (240 * index, 0, 240 * (index + 1) - 1, 379),
        caption: (240 * index, 0, 240 * (index + 1) - 1, 0),
    }
}

fn layout() -> DiagramLayout {
    DiagramLayout {
        panels: vec![
            panel(PanelKind::Crown, 0),
            panel(PanelKind::Pavilion, 1),
            panel(PanelKind::Profile, 2),
        ],
        enlarged: false,
        gear_teeth: TEETH,
        gear_index_offset: 0.0,
    }
}

/// A table that lists an index is drawn on the crown panel, but turning it changes
/// nothing: the panel offers no index handle and `HandleLayout::usable` rejects it. A
/// facet whose centroid lies a small share of its index lever from the axis offers none
/// either; a crown main well away from the axis keeps its index handle.
#[test]
fn a_diagram_table_that_lists_an_index_offers_no_index_handle() {
    let layout = layout();
    let crown = layout.panel(PanelKind::Crown).expect("the crown panel");
    let table = tier(0.0, &[0.0]);
    let frame = facet_frame(&table, Some(0.0), 0.0, &layout, Vec3::new(0.0, 0.3, 0.0));
    let handles = panel_handles(&frame, crown).expect("the crown panel carries the table");
    assert!(
        handles.available.angle,
        "premise: the table still offers its angle handle"
    );
    assert!(!handles.available.index, "a table turns nothing");
    assert!(handles.layout.index_tip.x.is_nan());
    assert!(!handles.layout.usable(HandleKind::Index));

    let main = tier(34.5, &[0.0]);
    let near_axis = facet_frame(&main, Some(0.0), 0.0, &layout, Vec3::new(0.02, 0.4, 0.0));
    let handles = panel_handles(&near_axis, crown).expect("the crown panel carries the crown main");
    assert!(!handles.available.index, "too near the axis to turn");
    assert!(!handles.layout.usable(HandleKind::Index));

    let away = facet_frame(&main, Some(0.0), 0.0, &layout, Vec3::new(0.5, 0.4, 0.0));
    let handles = panel_handles(&away, crown).expect("the crown panel carries the crown main");
    assert!(handles.available.index);
    assert!(handles.layout.usable(HandleKind::Index));
}
