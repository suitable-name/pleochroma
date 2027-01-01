//! Tests of cutting mode's step fingerprints: the versioned v2 form, the mast and depth
//! tolerance, the authored tokens (never display text), and the stored form pinned by a
//! literal signature.

use super::{plan_of, round_brilliant, step_for, step_named};
use crate::cutting_mode::{
    fingerprint::authored_tokens,
    progress::{MarkChange, Progress, StepState},
};
use pleochroma_cut_core::{Design, design::TierRef};

fn signature(design: &Design, name: &str) -> String {
    step_named(&plan_of(design), name).signature.clone()
}

#[test]
fn a_signature_is_versioned_and_the_same_every_time() {
    let design = round_brilliant();
    let first = plan_of(&design);
    let second = plan_of(&design);
    assert_eq!(first, second);
    for step in &first.steps {
        let parts: Vec<&str> = step.signature.split(':').collect();
        assert_eq!(parts.len(), 4, "{}", step.signature);
        assert_eq!(parts[0], "2", "the version tag: {}", step.signature);
        assert_eq!(parts[1].len(), 16, "{}", step.signature);
        assert!(
            parts[1].bytes().all(|b| b.is_ascii_hexdigit()),
            "{}",
            step.signature
        );
        assert!(
            !parts[2].is_empty() && !parts[3].is_empty(),
            "{}",
            step.signature
        );
    }
    let mut unique: Vec<&str> = first.steps.iter().map(|s| s.signature.as_str()).collect();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        unique.len(),
        first.steps.len(),
        "different tiers fingerprint differently"
    );
}

/// The stored fingerprint of the round brilliant's Table step hashes
/// `v2|f|C|g96|0.000000||-` with FNV-1a 64. Its mast is 0.320000 and its depth is absent.
#[test]
fn a_fingerprint_is_stable() {
    let design = round_brilliant();
    assert_eq!(signature(&design, "Table"), "2:a354eb12e4eb9915:0.320000:-");
}

/// The step fingerprint is hashed with the crate's one FNV-1a 64
/// (`pleochroma_solid::mesh_cache::fnv1a_64`): the published test vectors.
#[test]
fn the_cutting_mode_hash_is_the_shared_fnv() {
    use pleochroma_solid::mesh_cache::fnv1a_64;
    assert_eq!(fnv1a_64([]), 0xcbf2_9ce4_8422_2325);
    assert_eq!(fnv1a_64(*b"a"), 0xaf63_dc4c_8601_ec8c);
}

#[test]
fn the_signature_changes_with_the_angle() {
    let design = round_brilliant();
    let mut changed = design.clone();
    changed.tiers[5].angle_deg = -40.5;
    assert_ne!(
        signature(&design, "Pavilion Main"),
        signature(&changed, "Pavilion Main")
    );
    assert_eq!(
        signature(&design, "Table"),
        signature(&changed, "Table"),
        "another tier keeps its mark"
    );
}

#[test]
fn the_signature_changes_with_the_indices_but_not_their_order() {
    let design = round_brilliant();
    let mut added = design.clone();
    added.tiers[2].indices.push(3.0);
    assert_ne!(
        signature(&design, "Crown Main"),
        signature(&added, "Crown Main")
    );

    let mut reordered = design.clone();
    reordered.tiers[2].indices.reverse();
    assert_eq!(
        signature(&design, "Crown Main"),
        signature(&reordered, "Crown Main"),
        "the same positions in another order are the same cut"
    );
}

#[test]
fn the_signature_changes_with_the_depth_and_the_cheater_offset() {
    let mut design = Design::concave_fixture();
    let before = plan_of(&design);
    design.girdle_diameter_mm = Some(7.0);
    let after = plan_of(&design);

    let flat = TierRef::Flat(1);
    assert!(
        step_for(&before, flat).depth_mm.is_some(),
        "the fixture has a girdle width, so a depth in millimeters"
    );
    assert_ne!(
        step_for(&before, flat).depth_mm,
        step_for(&after, flat).depth_mm
    );
    assert_ne!(
        step_for(&before, flat).signature,
        step_for(&after, flat).signature,
        "a different depth is a different cut"
    );
    assert_ne!(
        step_named(&before, "Groove").signature,
        step_named(&after, "Groove").signature,
        "so is a tool of a different size in millimeters"
    );

    let mut with_offset = round_brilliant();
    let plain = signature(&with_offset, "Star");
    with_offset.cheater_offsets_deg.insert(1, 1.5);
    let offset_plan = plan_of(&with_offset);
    assert_eq!(
        step_named(&offset_plan, "Star").cheater_offset_deg,
        Some(1.5)
    );
    assert_ne!(step_named(&offset_plan, "Star").signature, plain);
}

#[test]
fn a_note_a_rename_and_the_instructions_leave_the_signature_alone() {
    let design = round_brilliant();
    let plain = plan_of(&design);

    let mut noted = design.clone();
    noted.tier_notes.insert(2, "  go slowly here  ".to_owned());
    let noted_plan = plan_of(&noted);
    assert_eq!(
        step_named(&noted_plan, "Crown Main").notes,
        "go slowly here"
    );
    assert_eq!(
        step_named(&noted_plan, "Crown Main").signature,
        step_named(&plain, "Crown Main").signature
    );

    let mut renamed = design;
    renamed.tiers[2].name = "Crown Mains".to_owned();
    let renamed_plan = plan_of(&renamed);
    assert_eq!(
        step_named(&renamed_plan, "Crown Mains").signature,
        step_named(&plain, "Crown Main").signature
    );

    let mut fixture = Design::concave_fixture();
    let before = signature(&fixture, "Dimple");
    fixture.concave_tiers[1].instructions = "Stop when the facet is polished".to_owned();
    assert_eq!(signature(&fixture, "Dimple"), before);
    fixture.concave_tiers[1].displacement[2] = 0.05;
    assert_ne!(signature(&fixture, "Dimple"), before, "the tool moved");
}

/// `signature` with the number in `slot` (2 the mast, 3 the cutting depth) moved by `delta`
/// and written with `decimals` places, as a stored mark carries it.
fn shifted(signature: &str, slot: usize, delta: f64, decimals: usize) -> String {
    let mut parts: Vec<String> = signature.split(':').map(str::to_owned).collect();
    assert_eq!(parts.len(), 4, "{signature}");
    let value: f64 = parts[slot].parse().expect("a stored number");
    parts[slot] = format!("{:.decimals$}", value + delta);
    parts.join(":")
}

/// The mast and the cutting depth stand beside the hash and are compared with half the step
/// the page shows: a mark stays done when the solved mast or depth moves within its tolerance
/// (4e-5 mast, 0.004 mm depth) and reads changed when it moves further (2e-4, 0.02 mm). Fails
/// when a stored mark must equal the current fingerprint text exactly.
#[test]
fn a_derived_value_inside_its_tolerance_keeps_the_mark() {
    let design = round_brilliant();
    let plan = plan_of(&design);
    let step = step_named(&plan, "Crown Main");
    let mut progress = Progress::default();
    let changes = progress.mark_done(step);
    progress.apply(&changes);
    assert_eq!(progress.state(step), StepState::Done);
    assert_eq!(
        step.signature.split(':').nth(3),
        Some("-"),
        "no girdle width, so no cutting depth"
    );

    let close = Progress::from_marks([(step.key.clone(), shifted(&step.signature, 2, 4e-5, 6))]);
    assert_eq!(
        close.state(step),
        StepState::Done,
        "a mast 4e-5 away is within the 5e-5 tolerance"
    );
    let far = Progress::from_marks([(step.key.clone(), shifted(&step.signature, 2, 2e-4, 6))]);
    assert_eq!(
        far.state(step),
        StepState::Changed,
        "a mast 2e-4 away is outside the tolerance"
    );

    let fixture = Design::concave_fixture();
    let fixture_plan = plan_of(&fixture);
    let flat = step_for(&fixture_plan, TierRef::Flat(1));
    assert!(
        flat.depth_mm.is_some(),
        "the fixture has a girdle width, so a depth in millimeters"
    );
    let depth_close =
        Progress::from_marks([(flat.key.clone(), shifted(&flat.signature, 3, 4e-3, 4))]);
    assert_eq!(
        depth_close.state(flat),
        StepState::Done,
        "a depth 0.004 mm away is within the 0.005 mm tolerance"
    );
    let depth_far =
        Progress::from_marks([(flat.key.clone(), shifted(&flat.signature, 3, 2e-2, 4))]);
    assert_eq!(
        depth_far.state(flat),
        StepState::Changed,
        "a depth 0.02 mm away is outside the tolerance"
    );
}

/// A tick stored under a fingerprint whose mast is within tolerance still ticks its chip, and
/// unticking another chip of a done step keeps it instead of rewriting it.
#[test]
fn a_tick_inside_the_tolerance_stays_ticked() {
    let plan = plan_of(&round_brilliant());
    let step = step_named(&plan, "Crown Main");
    let close = shifted(&step.signature, 2, 4e-5, 6);

    let progress = Progress::from_marks([(step.indices[0].key.clone(), close.clone())]);
    assert_eq!(progress.state(step), StepState::NotDone);
    assert!(progress.chip_ticked(step, 0));

    let mut progress = Progress::from_marks([
        (step.key.clone(), step.signature.clone()),
        (step.indices[1].key.clone(), close),
    ]);
    assert_eq!(progress.state(step), StepState::Done);
    let changes = progress.toggle_chip(step, 0);
    assert!(
        changes.iter().all(|change| !matches!(
            change,
            MarkChange::Mark { key, .. } if key == &step.indices[1].key
        )),
        "the tick within tolerance is kept: {changes:?}"
    );
    progress.apply(&changes);
    assert!(progress.chip_ticked(step, 1));
}

/// The fingerprint hashes fixed tokens of the authored values, never the display texts the
/// page and the sheet print: no side label, no `D/W` ratio label, no degree sign.
#[test]
fn the_fingerprint_hashes_no_display_text() {
    let round = round_brilliant();
    let solved = round.solve().expect("every tier is pinned");
    let sheet = round
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let round_plan = plan_of(&round);
    let position = round_plan
        .steps
        .iter()
        .position(|step| step.name == "Crown Main")
        .expect("the round brilliant has a Crown Main");
    let step = &round_plan.steps[position];
    let flat = authored_tokens(&round, step.side, &sheet.rows[position], &step.indices);

    let fixture = Design::concave_fixture();
    let solved = fixture.solve().expect("the fixture's flat tiers solve");
    let sheet = fixture
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let fixture_plan = plan_of(&fixture);
    let position = fixture_plan
        .steps
        .iter()
        .position(|step| step.name == "Groove")
        .expect("the fixture has a Groove");
    let step = &fixture_plan.steps[position];
    let concave = authored_tokens(&fixture, step.side, &sheet.rows[position], &step.indices);

    for (kind, tokens) in [("flat", &flat), ("concave", &concave)] {
        assert!(tokens.starts_with("v2|"), "{kind}: {tokens}");
        for display in ["Crown", "Pavilion", "D/W", "\u{b0}"] {
            assert!(
                !tokens.contains(display),
                "{kind}: the tokens hold the display text {display:?}: {tokens}"
            );
        }
    }
    assert!(flat.contains("|C|"), "{flat}");
    assert!(concave.contains("|P|"), "{concave}");
    assert!(concave.contains("|cyl|"), "{concave}");
}

/// A change of the index gear changes the fingerprint: the gear's signed tooth count is one
/// of the authored tokens, so every step of the design fingerprints differently on the
/// 72-tooth gear and a step marked on the 96-tooth gear reads changed.
#[test]
fn a_gear_change_changes_the_signature() {
    let design = round_brilliant();
    assert_eq!(design.meta.gear_teeth, 96);
    let mut changed = design.clone();
    changed.meta.gear_teeth = 72;
    let before = plan_of(&design);
    let after = plan_of(&changed);
    assert_eq!(after.gear_teeth, 72);
    for name in ["Pavilion Main", "Crown Main", "Table"] {
        assert_ne!(
            step_named(&before, name).signature,
            step_named(&after, name).signature,
            "{name}"
        );
    }
    let step = step_named(&before, "Crown Main");
    let mut progress = Progress::default();
    let marks = progress.mark_done(step);
    progress.apply(&marks);
    assert_eq!(progress.state(step), StepState::Done);
    assert_eq!(
        progress.state(step_named(&after, "Crown Main")),
        StepState::Changed,
        "the same cut on another gear is another cut"
    );
}
