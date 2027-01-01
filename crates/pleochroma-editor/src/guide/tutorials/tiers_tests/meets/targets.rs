//! The millimetre steps read the current, authored targets and Girdle width.

use super::{
    super::Form, Edit, Guide, Sim, TierTarget, enter_target, guide_named, millimetre_lessons,
};
use crate::view_model::row_format::tier_form_fields;

const TARGETS: [(usize, &str, i32, f64); 3] = [
    (1, "Pavilion Main", 3, 2.2),
    (2, "Table", 5, 3.2),
    (3, "Girdle", 4, 0.3),
];

fn sized_sim(guide: &Guide) -> Sim {
    let mut sim = Sim::start(&guide.starting_state);
    sim.apply(Edit::SetGirdleDiameterMm {
        girdle_diameter_mm: Some(6.5),
    });
    sim
}

pub(super) fn mm_target(kind: i32, value: f64) -> TierTarget {
    match kind {
        3 => TierTarget::DepthMm(value),
        4 => TierTarget::GirdleThicknessMm(value),
        5 => TierTarget::TableWidthMm(value),
        _ => panic!("unexpected millimetre target kind {kind}"),
    }
}

/// Model the desktop's `pick_meet` on a scale value. A changed segment clears the
/// draft and waits for typing. Only Enter on the filled form saves the target.
pub(super) fn pick_and_type(sim: &mut Sim, step: usize, name: &str, kind: i32, text: &str) {
    let guide = guide_named("tiers-meets-mm-targets");
    let row = sim.row(name);
    let fields = tier_form_fields(&sim.session.design, row).expect("the row has a form");
    let mut form = Form::new(
        &fields.angle,
        fields.constraint_kind,
        &fields.constraint_text,
        &fields.name,
        &fields.indices,
    );
    assert_eq!(form.kind, 2);
    assert_ne!(form.text, "");
    form.kind = kind;
    form.text.clear();
    assert_eq!(sim.session.design.tier_target(row), None);
    assert!(!sim.met(&guide.steps[step].goal), "{name}: segment alone");

    form.text.push_str(text);
    sim.save(fields.index, &form);
}

#[test]
fn millimetre_targets_use_an_absolute_tolerance_of_one_millionth() {
    for guide in millimetre_lessons() {
        for (step, name, kind, expected) in TARGETS {
            let mut sim = sized_sim(&guide);
            for (delta, accepted) in [
                (0.000_000_5, true),
                (0.000_002, false),
                (0.000_000_999, true),
                (0.000_001_001, false),
            ] {
                for value in [expected - delta, expected + delta] {
                    enter_target(&mut sim, name, kind, &value.to_string());
                    assert_eq!(
                        sim.met(&guide.steps[step].goal),
                        accepted,
                        "{name}: {value}"
                    );
                }
            }
        }
    }
}

#[test]
fn girdle_thickness_accepts_the_unrounded_result_of_arithmetic() {
    for guide in millimetre_lessons() {
        let mut sim = sized_sim(&guide);
        sim.edit_tier("Girdle", |form| {
            form.kind = 4;
            // The form snaps a sum within 1e-12 of a 1e-9 grid point onto it, so `0.1+0.2`
            // is stored as 0.3. This sum is 1e-10 off the grid and is stored as computed.
            form.text = "0.1+0.2000000001".to_owned();
        });
        let saved = sim.session.design.tier_target(sim.row("Girdle"));
        assert_eq!(
            saved,
            Some(TierTarget::GirdleThicknessMm(0.1 + 0.200_000_000_1))
        );
        assert_ne!(saved, Some(TierTarget::GirdleThicknessMm(0.3)));
        assert!(sim.met(&guide.steps[3].goal));
    }
}

#[test]
fn millimetre_targets_stop_counting_when_the_girdle_width_changes() {
    for guide in millimetre_lessons() {
        for (step, name, kind, value) in TARGETS {
            let mut sim = sized_sim(&guide);
            enter_target(&mut sim, name, kind, &value.to_string());
            let goal = &guide.steps[step].goal;
            assert!(sim.met(goal));
            for width in [None, Some(6.4), Some(6.500_000_5), Some(6.5)] {
                sim.apply(Edit::SetGirdleDiameterMm {
                    girdle_diameter_mm: width,
                });
                let design = &sim.session.design;
                assert_eq!(design.girdle_diameter_mm, width);
                assert_eq!(
                    design.tier_target(sim.row(name)),
                    Some(mm_target(kind, value))
                );
                assert_eq!(sim.met(goal), width == Some(6.5), "{name}: {width:?}");
            }
        }
    }
}

#[test]
fn nonfinite_millimetre_targets_do_not_finish_a_step() {
    for guide in millimetre_lessons() {
        for (step, name, kind, value) in TARGETS {
            let mut sim = sized_sim(&guide);
            enter_target(&mut sim, name, kind, &value.to_string());
            let goal = &guide.steps[step].goal;
            assert!(sim.met(goal));
            // The form rejects nonfinite inputs. Corrupt only the stored value.
            let id = sim.session.design.tier_ids[sim.row(name)];
            for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let targets = &mut sim.session.design.tier_targets;
                *targets.get_mut(&id).expect("saved target") = mm_target(kind, bad);
                assert!(!sim.met(goal), "{name}: {bad}");
            }
        }
    }
}
