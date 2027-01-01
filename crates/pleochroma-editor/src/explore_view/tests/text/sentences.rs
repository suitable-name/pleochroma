//! The forms of the sentence builders: the main effect, the weakness list, the gate refusals,
//! the held-back line and the reasons a move type was not tried.

use super::{brilliant, culet_params, path_of, result_of};
use crate::explore_view::{
    cards::card_view,
    tests::figures,
    text::{
        cost_phrase, effect_sentence, gate_failure_sentence, held_back_sentence, tried_rows,
        weakness_sentence,
    },
};
use pleochroma::color::metrics::AsetAreaShares;
use pleochroma_cut_core::explore::{
    Cost, FamilyTried, GateFailure, GateFailureKind, GuardedFigure, MoveFamily, NotTried, Region,
    TriedSummary, Weakness, WeaknessKind, WeaknessValue,
};

/// The weakness sentences that read the same whatever values the weakness carries.
const FIXED_WEAKNESS_SENTENCES: [(WeaknessKind, Region, &str); 9] = [
    (
        WeaknessKind::OneNoteCenter,
        Region::Center,
        "The center returns light from one direction only. It is bright, but there is little contrast between its facets.",
    ),
    (
        WeaknessKind::Static,
        Region::Center,
        "The center changes little when the stone is rocked.",
    ),
    (
        WeaknessKind::Static,
        Region::Face,
        "The stone changes little when it is rocked.",
    ),
    (
        WeaknessKind::CoarseCenter,
        Region::Center,
        "The center shows a few large reflections where the rest of the stone shows many small ones.",
    ),
    (
        WeaknessKind::LowContrast,
        Region::Face,
        "Light and dark are spread evenly; the pattern has little contrast.",
    ),
    (
        WeaknessKind::WeakFire,
        Region::Face,
        "Little colored fire for this material.",
    ),
    (
        WeaknessKind::WeakSparkle,
        Region::Face,
        "Few facets switch on and off when the stone moves.",
    ),
    (
        WeaknessKind::Cuttability,
        Region::Face,
        "Some facets are hard to cut. The Checks name them.",
    ),
    (
        WeaknessKind::DarkCenter,
        Region::Center,
        "The center is darker than the rim because the light travels furthest there.",
    ),
];

/// The zone shares of a table-up pass with only `contrast` set.
fn aset(contrast: f32) -> AsetAreaShares {
    AsetAreaShares {
        red_pct: 0.0,
        green_pct: 0.0,
        blue_pct: 0.0,
        leak_pct: 0.0,
        lost_pct: 0.0,
        contrast,
    }
}

/// A weakness of `kind` at `region` with the given measured values.
fn weakness(kind: WeaknessKind, region: Region, values: &[(WeaknessValue, f32)]) -> Weakness {
    Weakness {
        kind,
        region,
        severity: 0.5,
        values: values.to_vec(),
    }
}

#[test]
fn every_effect_sentence_has_its_form() {
    let (mut base, mut path) = (figures(), figures());
    base.pattern.center.observer_pct = 37.0;
    path.pattern.center.observer_pct = 6.0;
    base.pattern.center.zone_evenness = 0.2;
    path.pattern.center.zone_evenness = 0.5;
    base.pattern.center.static_pct = 50.0;
    path.pattern.center.static_pct = 20.0;
    base.pattern.face.static_pct = 50.0;
    path.pattern.face.static_pct = 20.0;
    base.pattern.center.grain_pct = 55.0;
    path.pattern.center.grain_pct = 20.0;
    base.small_tilt_windowing_pct = Some([10.0, 20.0, 11.0, 45.0]);
    path.small_tilt_windowing_pct = Some([10.0, 0.4, 28.0, 5.0]);
    base.dark_pocket_pct = 34.0;
    path.dark_pocket_pct = 0.4;
    base.table_up.aset = Some(aset(2.0));
    path.table_up.aset = Some(aset(8.5));
    base.table_up.fire_index = 12.0;
    path.table_up.fire_index = 18.0;
    base.pattern.face.edge_pct = 31.0;
    path.pattern.face.edge_pct = 64.0;
    base.shape.volumetric_yield = Some(0.25);
    path.shape.volumetric_yield = Some(0.5);
    path.shape.facet_count = 30;
    base.pattern.center.lit_pct = 40.0;
    path.pattern.center.lit_pct = 80.0;
    let effect = |kind: WeaknessKind, region: Region| effect_sentence(kind, region, &base, &path);
    assert_eq!(
        effect(WeaknessKind::ViewerReflection, Region::Center),
        "the viewer's reflection in the center shrinks from 37 % to 6 %"
    );
    assert_eq!(
        effect(WeaknessKind::OneNoteCenter, Region::Center),
        "the light mix of the center rises from 20 to 50"
    );
    assert_eq!(
        effect(WeaknessKind::Static, Region::Center),
        "the center now flashes when the stone is rocked"
    );
    assert_eq!(
        effect(WeaknessKind::Static, Region::Face),
        "the stone now flashes when it is rocked"
    );
    assert_eq!(
        effect(WeaknessKind::CoarseCenter, Region::Center),
        "the pattern size of the center shrinks from 55 % to 20 %"
    );
    assert_eq!(
        effect(WeaknessKind::SmallTiltWindow, Region::Face),
        "the window at 10\u{b0} closes"
    );
    assert_eq!(
        effect(WeaknessKind::DarkPocket, Region::Center),
        "the dark patch disappears"
    );
    assert_eq!(
        effect(WeaknessKind::LowContrast, Region::Face),
        "contrast rises from 2.0 to 8.5"
    );
    assert_eq!(
        effect(WeaknessKind::WeakFire, Region::Face),
        "fire rises from 12.0 % to 18.0 %"
    );
    assert_eq!(
        effect(WeaknessKind::WeakSparkle, Region::Face),
        "more facets now switch on and off when the stone moves"
    );
    assert_eq!(
        effect(WeaknessKind::YieldOrDepth, Region::Face),
        "the yield rises from 25.0 % to 50.0 %"
    );
    assert_eq!(
        effect(WeaknessKind::Cuttability, Region::Face),
        "the facet count shrinks from 41 to 30"
    );
    assert_eq!(
        effect(WeaknessKind::DarkCenter, Region::Center),
        "the brightness of the center rises from 40 % to 80 %"
    );
    // Without its figure a detector falls back to a plain sentence.
    let (plain_base, plain_path) = (figures(), figures());
    assert_eq!(
        effect_sentence(
            WeaknessKind::LowContrast,
            Region::Face,
            &plain_base,
            &plain_path
        ),
        "low contrast changes"
    );
}

#[test]
fn an_unaddressed_path_picks_the_gain_with_the_largest_change_over_its_own_band() {
    let mut path = path_of(1, culet_params(), WeaknessKind::Static);
    path.base_figures.pattern.center.observer_pct = 45.0;
    path.figures.pattern.center.observer_pct = 5.0;
    path.figures.table_up.brilliance_pct = 95.0;
    path.base_figures.small_tilt_windowing_pct = Some([10.0, 20.0, 11.0, 30.0]);
    path.figures.small_tilt_windowing_pct = Some([10.0, 15.0, 28.0, 44.0]);
    let result = result_of(Vec::new(), Vec::new());

    // Five over 2.6 beats ten over six and forty over 29.1.
    let card = card_view(&result, &path);
    assert_eq!(card.addresses, "");
    assert_eq!(card.chips[0].text, "Window at 10\u{b0} 15 % \u{2212}5");
    assert!(
        card.sentence
            .contains("the window at 10\u{b0} shrinks from 20 % to 15 %")
    );

    path.figures.small_tilt_windowing_pct = None;
    let fallback = card_view(&result, &path);
    assert_eq!(fallback.chips[0].text, "Brilliance 95.0 +10.0");
    assert!(fallback.sentence.contains("brilliance rises from 85.0 to 95.0"));
}

#[test]
fn every_weakness_sentence_has_its_form() {
    let say = |kind: WeaknessKind, region: Region, values: &[(WeaknessValue, f32)]| {
        weakness_sentence(&weakness(kind, region, values))
    };
    for (kind, region, expected) in FIXED_WEAKNESS_SENTENCES {
        assert_eq!(say(kind, region, &[]), expected);
    }
    assert_eq!(
        say(
            WeaknessKind::ViewerReflection,
            Region::Center,
            &[(WeaknessValue::CenterObserverPct, 26.5)],
        ),
        "About a quarter of the center mirrors the viewer, so it goes dark when you look straight down."
    );
    assert_eq!(
        say(WeaknessKind::ViewerReflection, Region::Center, &[]),
        "Part of the center mirrors the viewer, so it goes dark when you look straight down."
    );
    assert_eq!(
        say(
            WeaknessKind::SmallTiltWindow,
            Region::Face,
            &[
                (WeaknessValue::TiltDegrees, 10.0),
                (WeaknessValue::SmallTiltWindowingPct, 18.0),
            ],
        ),
        "Tilted by 10\u{b0}, about 18 % of the stone becomes a window."
    );
    assert_eq!(
        say(
            WeaknessKind::SmallTiltWindow,
            Region::Face,
            &[(WeaknessValue::TiltDegrees, 10.0)],
        ),
        "The window opens at a small tilt."
    );
    assert_eq!(
        say(WeaknessKind::SmallTiltWindow, Region::Face, &[]),
        "The window opens at a small tilt."
    );
    assert_eq!(
        say(WeaknessKind::DarkPocket, Region::Center, &[]),
        "A patch in the center stays dark however the stone is rocked."
    );
    assert_eq!(
        say(WeaknessKind::DarkPocket, Region::Mid, &[]),
        "A patch between the center and the rim stays dark however the stone is rocked."
    );
    assert_eq!(
        say(WeaknessKind::DarkPocket, Region::Rim, &[]),
        "A patch near the rim stays dark however the stone is rocked."
    );
    assert_eq!(
        say(WeaknessKind::DarkPocket, Region::Face, &[]),
        "A patch of the stone stays dark however the stone is rocked."
    );
    assert_eq!(
        say(
            WeaknessKind::YieldOrDepth,
            Region::Face,
            &[(WeaknessValue::YieldPct, 21.0)],
        ),
        "The stone keeps 21 % of the preform."
    );
    assert_eq!(
        say(
            WeaknessKind::YieldOrDepth,
            Region::Face,
            &[(WeaknessValue::DepthPct, 73.0)],
        ),
        "Depth is 73 % of the width."
    );
    assert_eq!(
        say(WeaknessKind::YieldOrDepth, Region::Face, &[]),
        "The yield or the depth is awkward."
    );
}

#[test]
fn share_phrase_picks_the_nearest_fraction() {
    let share = |percent: f32| {
        weakness_sentence(&weakness(
            WeaknessKind::ViewerReflection,
            Region::Center,
            &[(WeaknessValue::CenterObserverPct, percent)],
        ))
    };
    assert!(
        share(10.5).starts_with("About a tenth of the center"),
        "{}",
        share(10.5)
    );
    assert!(
        share(20.0).starts_with("About a fifth of the center"),
        "{}",
        share(20.0)
    );
    assert!(
        share(25.0).starts_with("About a quarter of the center"),
        "{}",
        share(25.0)
    );
    assert!(
        share(33.0).starts_with("About a third of the center"),
        "{}",
        share(33.0)
    );
    assert!(
        share(49.0).starts_with("About half of the center"),
        "{}",
        share(49.0)
    );
    assert!(
        share(40.0).starts_with("About 40 % of the center"),
        "{}",
        share(40.0)
    );
}

#[test]
fn every_gate_failure_has_its_sentence() {
    let design = brilliant();
    let pavilion = design
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the brilliant has a Pavilion Main");
    assert_eq!(design.tier_codes().flat[pavilion].code, "P1");
    let cases = [
        (
            GateFailureKind::Solve,
            "The design does not solve with these facets",
        ),
        (
            GateFailureKind::NotClosed,
            "The stone does not close with these facets",
        ),
        (
            GateFailureKind::MoreFloatingTiers,
            "No meet point for these facets on the stone as cut",
        ),
        (
            GateFailureKind::GirdleNotLevel,
            "The girdle would not stay level",
        ),
        (
            GateFailureKind::GirdleBandThinner,
            "The girdle would get too thin",
        ),
        (
            GateFailureKind::GirdleThinnestPoint,
            "The girdle would be too thin at its thinnest point",
        ),
        (
            GateFailureKind::GirdleWallLost,
            "The girdle would lose a wall",
        ),
        (
            GateFailureKind::OutlineChanged,
            "The outline of the girdle would change",
        ),
        (
            GateFailureKind::UndersizedFacet,
            "A facet would be too small to polish",
        ),
        (GateFailureKind::VanishedFacet, "A facet would vanish"),
        (GateFailureKind::OffGear, "An index would be off the gear"),
        (
            GateFailureKind::IncompleteOrbit,
            "The index set would not repeat evenly around the stone",
        ),
        (
            GateFailureKind::UnsafeAngle,
            "This angle is not safe for the stone",
        ),
        (
            GateFailureKind::BelowCriticalAngle,
            "A pavilion facet must be at least 2\u{b0} above the critical angle",
        ),
        (
            GateFailureKind::OutOfOrder,
            "A tier would meet a tier that is cut later",
        ),
        (
            GateFailureKind::Relations,
            "The tier relations would not hold",
        ),
        (
            GateFailureKind::DuplicateName,
            "Two tiers would have the same name",
        ),
    ];
    for (kind, reason) in cases {
        let failure = GateFailure::new(kind, vec![pavilion, 99]);
        assert_eq!(
            gate_failure_sentence(&failure, &design),
            format!("{reason} (P1, new tier)")
        );
    }
}

#[test]
fn held_back_sentence_lists_three_families() {
    assert_eq!(
        held_back_sentence(&[MoveFamily::Culet, MoveFamily::Star, MoveFamily::Girdle]).as_deref(),
        Some("Culet facets, star tier and girdle facets found no meet point.")
    );
}

#[test]
fn every_not_tried_reason_is_worded() {
    let texts = |why: NotTried| -> Vec<String> {
        tried_rows(&TriedSummary {
            families: MoveFamily::ALL
                .iter()
                .map(|&family| FamilyTried::skipped(family, why))
                .collect(),
        })
        .into_iter()
        .map(|row| row.text)
        .collect()
    };
    for (why, reason) in [
        (
            NotTried::NotRequested,
            "this run was limited to other moves",
        ),
        (NotTried::NotApplicable, "this design has no place for it"),
        (NotTried::OverBudget, "the run size allows fewer move types"),
    ] {
        let rows = texts(why);
        assert_eq!(rows.len(), MoveFamily::ALL.len());
        for text in rows {
            assert_eq!(text, format!("not tried, {reason}"));
        }
    }
}

#[test]
fn every_cost_phrase_has_its_form() {
    let (base, path) = (figures(), figures());
    let phrase = |figure: GuardedFigure, worsening: f32| {
        cost_phrase(
            &Cost {
                figure,
                worsening,
                cost: 0.2,
            },
            &[],
            &base,
            &path,
        )
    };
    assert_eq!(
        phrase(GuardedFigure::TableUpWindowing, 2.5),
        "windowing +2.5 points"
    );
    assert_eq!(
        phrase(GuardedFigure::RatedTiltBrilliance, 1.0),
        "tilted brilliance \u{2212}1 point"
    );
    assert_eq!(
        phrase(GuardedFigure::RatedTiltWindowing, 0.8),
        "tilted windowing +0.8 points"
    );
    assert_eq!(
        phrase(GuardedFigure::FacetCount, 1.0),
        "1 more facet to cut"
    );
    assert_eq!(
        phrase(GuardedFigure::FacetCount, 12.0),
        "12 more facets to cut"
    );
}
