//! Editing an index keeps the cheater offset separate. Export folds it into the indices.

use super::*;
use crate::session::EditorSession;
use glam::DVec3;
use pleochroma_cut_core::{Edit, History, design::tier_plane_ranges_aligned};

const P1: usize = 3;

fn pavilion(offset_deg: f64) -> Design {
    let mut design = fixture();
    assert_eq!(design.meta.gear_teeth, 96);
    assert_eq!(design.tiers[P1].name, "P1");
    assert_eq!(design.tiers[P1].indices, [0.0, 24.0, 48.0, 72.0]);
    design.tiers[P1].detached = vec![0.0];
    design.cheater_offsets_deg.insert(P1, offset_deg);
    design
}

#[test]
fn the_text_of_a_design_with_a_cheater_offset_carries_its_own_indices() {
    let mut design = pavilion(1.5);
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: groove(),
        })
        .expect("the groove adds");
    let solved = design.solve().expect("pinned tiers");
    let mut expected = design
        .try_to_asc_schedule_from_solved_with(&solved, &[])
        .expect("the unshifted schedule");
    design.append_concave_footnotes(&mut expected);
    expected.line_ending = AscLineEnding::Lf;

    let text = text_of(&design);
    assert!(text.contains("a -41 0.67 0 n P1 24 48 72\n"), "{text}");
    assert_eq!(text.matches("  [concave tier]\n").count(), 2, "{text}");
    assert!(!text.contains('\r'));
    assert_eq!(text, to_asc_string(&expected).expect("the schedule writes"));
}

#[test]
fn export_shifts_the_pavilion_by_four_tenths_of_a_tooth() {
    let design = pavilion(1.5);
    let solved = design.solve().expect("pinned tiers");
    let export = design
        .try_to_asc_schedule_for_export_with(&solved, &[])
        .expect("export schedule");
    // 1.5 degrees on a 96-tooth gear is 0.4 teeth.
    assert_eq!(export.tiers[P1].indices, [0.4, 24.4, 48.4, 72.4]);
    let editable = text_of(&design);
    assert!(
        editable.contains("a -41 0.67 0 n P1 24 48 72\n"),
        "{editable}"
    );
}

fn assert_pavilion_normals(design: &Design, offset_deg: f64) {
    let masts = design.solve_aligned().expect("pinned tiers");
    let planes = design.planes_from_aligned(&masts);
    let ranges = tier_plane_ranges_aligned(design, &masts);
    let pavilion = &planes[ranges[P1].clone()];
    assert_eq!(pavilion.len(), 3);

    // P1 is 41 degrees below the girdle. The three remaining indices are quarter
    // turns apart. Production constructs the unturned normals in single precision.
    let (radial, down) = 41.0_f64.to_radians().sin_cos();
    for (&(normal, _), base_deg) in pavilion.iter().zip([0.0, 90.0, 180.0]) {
        let azimuth = base_deg + offset_deg;
        let (sin, cos) = azimuth.to_radians().sin_cos();
        let expected = DVec3::new(radial * cos, -down, radial * sin);
        assert!(
            normal.distance(expected) < 1e-6,
            "at {azimuth} degrees, expected {expected:?}, got {normal:?}"
        );
    }
}

fn remove_last_pavilion_index(offset_deg: f64) {
    let before = pavilion(offset_deg);
    let base = text_of(&before);
    assert!(base.contains("a -41 0.67 0 n P1 24 48 72\n"), "{base}");
    let parsed = parse_text(&base).expect("generated text parses");
    let tier = &parsed.schedule.tiers[P1];
    assert_eq!(tier.name(), "P1");
    assert_eq!(tier.indices, [0.0, 24.0, 48.0, 72.0], "{base}");

    let edited = base.replacen("n P1 24 48 72", "n P1 24 48", 1);
    assert_ne!(edited, base);
    let plan = plan_apply(&before, &base, &edited, &[]).expect("plans");
    assert!(plan.report.lost.is_empty(), "{:?}", plan.report);

    let mut session = EditorSession::with_history(before.clone(), History::new());
    assert!(apply_plan(&mut session, plan).expect("applies").is_some());
    let design = &session.design;
    assert_eq!(design.tier_ids, before.tier_ids);
    assert_eq!(design.tiers[P1].indices, [0.0, 24.0, 48.0]);
    assert_eq!(design.cheater_offset_deg(P1), Some(offset_deg));
    assert_eq!(design.tiers[P1].detached, [0.0]);
    assert_pavilion_normals(design, offset_deg);

    assert_eq!(session.history_entries().len(), 1);
    assert!(session.undo().expect("undo works").is_some());
    assert_eq!(session.design, before);
    assert_eq!(session.design.tier_ids, before.tier_ids);
}

#[test]
fn removing_an_index_keeps_the_detached_mark_and_turns_the_planes_once() {
    remove_last_pavilion_index(1.5);
}

#[test]
fn removing_an_index_with_zero_offset_keeps_the_detached_mark_and_directions() {
    remove_last_pavilion_index(0.0);
}
