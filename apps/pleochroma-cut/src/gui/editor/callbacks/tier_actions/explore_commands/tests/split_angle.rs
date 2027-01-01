//! The angle Split Tier starts with: the untouched field changes nothing.

use pleochroma::optics::{dispersion::DispersionModel, materials::GemMaterial};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta, explore::BaseAnalysis,
};

use super::{
    super::{
        evaluate::{evaluate_split, split_offset},
        facts::{angle_floor, floor_text, read_angle},
        opening::open_split,
        types::{ANGLE_NOT_A_NUMBER, NO_TIER_TEXT, Outcome, Refusal, Verdict, start_inputs},
    },
    named_material,
};

/// The row of the Pavilion Main of the standard round brilliant.
const PAVILION_MAIN: usize = 5;

/// The standard round brilliant with its Pavilion Main at `angle_deg`.
pub(super) fn brilliant_with_main_at(angle_deg: f64) -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.tiers[PAVILION_MAIN].angle_deg = angle_deg;
    design
}

fn analysis(design: &Design, material: &GemMaterial) -> BaseAnalysis {
    BaseAnalysis::build(design, material, None).expect("solves")
}

fn refusal_of(outcome: Outcome) -> Refusal {
    match outcome.verdict {
        Verdict::Refused(refusal) => refusal,
        Verdict::Ready(_) => panic!("the split must be refused"),
    }
}

#[test]
fn an_untouched_split_keeps_the_angle_bit_for_bit() {
    for (angle, text) in [
        (-41.237, "41.237"),
        (-34.700_000_002_980_23, "34.7"),
        (-41.100_000_001_49, "41.1"),
    ] {
        let design = brilliant_with_main_at(angle);
        let base = analysis(&design, &named_material(&design));
        let opened = open_split(&base, PAVILION_MAIN);
        assert_eq!(opened.inputs.angle_text, text);
        let typed = read_angle(&opened.inputs.angle_text).expect("a number");
        assert_eq!(
            split_offset(angle, typed).to_bits(),
            0.0_f64.to_bits(),
            "{text}"
        );
        assert_eq!(open_split(&base, 999).inputs.angle_text, "");
    }
}

#[test]
fn a_typed_split_angle_is_a_change_however_small() {
    let large = split_offset(-41.237, 41.24);
    assert!(large > 0.0 && (large - 0.003).abs() < 1e-12, "{large}");
    let small = split_offset(-41.237, 41.237_000_1);
    assert!(small > 0.0 && (small - 1e-7).abs() < 1e-12, "{small}");
    assert_eq!(
        split_offset(-41.237, 41.237).to_bits(),
        0.0_f64.to_bits()
    );

    let design = brilliant_with_main_at(-41.237);
    let base = analysis(&design, &named_material(&design));
    let split = |tier: usize, text: &str| {
        refusal_of(evaluate_split(
            &base,
            tier,
            &start_inputs(text.to_owned(), 1),
        ))
    };
    for text in ["abc", "0", "90"] {
        let refusal = split(PAVILION_MAIN, text);
        assert_eq!(refusal.text, ANGLE_NOT_A_NUMBER, "{text}");
        assert!(refusal.on_angle, "{text}");
    }
    let under = split(PAVILION_MAIN, "10");
    assert_eq!(under.text, floor_text(&base));
    assert!(under.on_angle);
    assert_eq!(split(2, "41").text, "Only a pavilion tier can be split.");
    assert_eq!(split(99, "41").text, NO_TIER_TEXT);
}

#[test]
fn a_tier_just_above_the_floor_opens_without_a_refusal() {
    let design = brilliant_with_main_at(-42.494);
    let mut material = named_material(&design);
    material.dispersion = DispersionModel::Cauchy {
        a: 1.54,
        b: 0.0,
        c: 0.0,
    };
    let base = analysis(&design, &material);
    let floor = angle_floor(&base);
    assert!(floor < 42.494 && floor > 42.49, "{floor}");

    let opened = open_split(&base, PAVILION_MAIN);
    let outcome = evaluate_split(&base, PAVILION_MAIN, &opened.inputs);
    if let Verdict::Refused(refusal) = &outcome.verdict {
        assert_ne!(refusal.text, floor_text(&base));
    }
    let typed = evaluate_split(&base, PAVILION_MAIN, &start_inputs("42.49".to_owned(), 1));
    let refusal = refusal_of(typed);
    assert_eq!(refusal.text, floor_text(&base));
    assert!(refusal.on_angle);
}
