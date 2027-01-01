//! A design whose masts can be worked out by hand, and what the tests read of the page.
//!
//! The pavilion's two tiers are cut to a center point, so their masts follow from their
//! angles alone: the first one's plane goes through the point at radius 1 on the girdle
//! line, `sin a`; the second one's through the same point on the axis,
//! `sin a1 * cos a2 / cos a1`. Girdle, crown and table have fixed masts.

use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    design::{ConstraintTier, Design, TierTarget},
    native::{DesignExtras, design_to_string},
    templates::TEMPLATES,
};
use pleochroma_web::{TierTableModel, harness::Page};
use slint::{ComponentHandle, Model};

/// The table row of the first pavilion tier.
pub const PAVILION_ROW: usize = 1;

/// The tier table's `(angle, mast)` texts at 41 degrees: girdle, both pavilion tiers
/// (`sin 41` and `sin 41 * cos 42 / cos 41`), crown and table.
pub const ROWS_AT_41: [(&str, &str); 5] = [
    ("90.00", "1.0000"),
    ("41.00", "0.6561"),
    ("42.00", "0.6460"),
    ("34.50", "0.6000"),
    ("0.00", "0.3000"),
];

fn tier(name: &str, angle_deg: f64, indices: Vec<f64>, mast: Option<f64>) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_owned(),
        indices,
        constraint: mast.map_or(MeetConstraint::MeetExisting, MeetConstraint::ScaleReference),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// The wheel positions `first`, `first + step`, ... below 96.
fn around(first: u8, step: u8) -> Vec<f64> {
    (first..96)
        .step_by(usize::from(step))
        .map(f64::from)
        .collect()
}

/// The design file's text, with the first pavilion tier at `pavilion_deg` degrees.
pub fn center_points(pavilion_deg: f64) -> String {
    file_text(&center_points_design(pavilion_deg))
}

/// `design` as a design file's text.
pub fn file_text(design: &Design) -> String {
    design_to_string(design, None, &DesignExtras::default()).expect("the design saves")
}

/// The design of [`center_points`], for a test that changes it before opening it.
pub fn center_points_design(pavilion_deg: f64) -> Design {
    let spec = &TEMPLATES[0];
    let fresh = spec.fresh_spec(spec.default_material_selection());
    let empty = Design::try_fresh_from_spec(fresh).expect("the template's schedule is valid");
    let tiers = vec![
        tier("G1", 90.0, around(0, 6), Some(1.0)),
        tier("P1", -pavilion_deg, around(0, 12), None),
        tier("P2", -42.0, around(6, 12), None),
        tier("C1", 34.5, around(0, 12), Some(0.6)),
        tier("T", 0.0, Vec::new(), Some(0.3)),
    ];
    let mut design = Design::new(empty.preform, empty.meta, tiers);
    design.material = empty.material;
    for at in [1, 2] {
        design
            .tier_targets
            .insert(design.tier_ids[at], TierTarget::CenterPoint);
    }
    design
}

/// The page's design as a design file's text: every bit of the design, nothing else.
pub fn design_text(page: &Page) -> String {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    design_to_string(&state.session.design, None, &DesignExtras::default())
        .expect("the design saves")
}

/// The tier table's `(angle, mast)` texts.
pub fn rows(page: &Page) -> Vec<(String, String)> {
    page.ui()
        .global::<TierTableModel>()
        .get_rows()
        .iter()
        .map(|row| (row.angle_deg.to_string(), row.mast.to_string()))
        .collect()
}

/// [`rows`]' expected form.
pub fn texts(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|&(angle, mast)| (angle.to_owned(), mast.to_owned()))
        .collect()
}

/// Opens `design` and lets its solve finish.
pub fn open(page: &Page, design: &str) {
    page.open_design(design);
    page.wait_ms(300);
    page.workers().finish_solves();
}

/// Types `angle` into the first pavilion tier's cell and presses Return; the solve is
/// posted and not yet computed.
pub fn type_pavilion_angle(page: &Page, angle: &str) {
    page.double_click_nth_id("TierTableRow::angle-cell", PAVILION_ROW);
    page.type_text(angle);
    page.press("Return");
    page.wait_ms(300);
}
