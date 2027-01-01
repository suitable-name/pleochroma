//! What a saved stamp and a scoring identity compare by value.

use super::{
    super::{
        OptimizationProvenance, OptimizeConfig, OptimizeOptions, PatternGoal, PatternTerm,
        ShapeTarget, authoring_identity,
        look::{LookBaseline, LookGuard, RowSearch},
        options::MAX_KEPT_CANDIDATES,
        provenance::scoring_identity,
    },
    fixtures::brilliant,
    stamped::{baseline_of, bipyramid, facts_of},
};
use crate::meet_preservation::{PreservationPolicy, PreservationViolation, SearchDiagnostics};
use glam::DVec3;
use pleochroma::{
    color::metrics::PatternRequest,
    geometry::meet_solver::MeetConstraint,
    optics::{materials::GemMaterial, raytracer::LightingPreset},
};
use std::sync::Arc;

/// A stamp built from texts allocated for this call alone.
fn stamp_value() -> OptimizationProvenance {
    let design = bipyramid();
    OptimizationProvenance {
        source: Arc::from(String::from("source")),
        candidate: String::from("candidate"),
        scoring: Arc::from(String::from("scoring")),
        policy: PreservationPolicy::OPTIMIZE,
        masts: vec![(0, 0.5, 0.6), (4, 0.5, 0.55)],
        diagnostics: SearchDiagnostics::default(),
        preservation: facts_of(&design, &design),
    }
}

/// Fails when equality compares allocations instead of text, the
/// shared text is not a plain string on the wire, or the diagnostics travel.
#[test]
fn a_saved_stamp_comes_back_equal_by_value() {
    let mut stamp = stamp_value();
    let other = stamp_value();
    assert!(!Arc::ptr_eq(&stamp.source, &other.source));
    assert_eq!(stamp, other);
    stamp.diagnostics.iterations = 7;
    let wire = serde_json::to_value(&stamp).expect("serializes");
    assert_eq!(wire["source"], serde_json::json!("source"));
    assert_eq!(wire["scoring"], serde_json::json!("scoring"));
    assert!(wire.get("diagnostics").is_none());
    let back: OptimizationProvenance = serde_json::from_value(wire).expect("reads back");
    assert_eq!(back, stamp);
    assert_eq!(back.diagnostics, SearchDiagnostics::default());
    assert_eq!(back.preservation, stamp.preservation);
    assert_eq!(stamp, other, "diagnostics are not part of the value");
}

/// Fails when one of the five identity terms is dropped from
/// equality.
#[test]
fn each_identity_field_alone_makes_two_stamps_differ() {
    let base = stamp_value();
    let changed: [fn(&mut OptimizationProvenance); 7] = [
        |s| s.source = Arc::from("sourcf"),
        |s| s.candidate.push('!'),
        |s| s.scoring = Arc::from("scorinh"),
        |s| s.policy = PreservationPolicy::RETARGET,
        |s| s.masts[0].0 = 1,
        |s| s.masts[1].1 = 0.51,
        |s| s.masts[1].2 = 0.56,
    ];
    for (position, change) in changed.into_iter().enumerate() {
        let mut other = stamp_value();
        change(&mut other);
        assert_ne!(other, base, "change {position}");
    }
}

/// Fails when damaged JSON is read into a stamp.
#[test]
fn damaged_saved_stamps_are_refused() {
    let wire = serde_json::to_value(stamp_value()).expect("serializes");
    let read = serde_json::from_value::<OptimizationProvenance>;
    assert!(read(wire.clone()).is_ok(), "control");
    let mut numeric = wire.clone();
    numeric["source"] = serde_json::json!(5);
    assert!(read(numeric).is_err());
    for field in [
        "source",
        "candidate",
        "scoring",
        "policy",
        "masts",
        "preservation",
    ] {
        let mut short = wire.clone();
        short
            .as_object_mut()
            .expect("an object")
            .remove(field)
            .expect("the field is written");
        assert!(read(short).is_err(), "without {field}");
    }
    let text = serde_json::to_string(&stamp_value()).expect("serializes");
    assert!(serde_json::from_str::<OptimizationProvenance>(&text[..text.len() - 1]).is_err());
}

/// Fails when the source identity leaves the tier ids or a mast
/// out: the two designs of the first pair compare equal as designs.
#[test]
fn the_source_identity_sees_a_tier_id_or_one_mast_alone() {
    let design = bipyramid();
    let mut stamp = stamp_value();
    stamp.source = authoring_identity(&design).expect("serializes").into();
    stamp
        .check_source(&bipyramid())
        .expect("an independent equal design is the same source");

    // The ids of two tiers no relation reads or drives (the second tier follows the first):
    // every per-tier map still names the same positions, so only the ids differ.
    let mut renumbered = design.clone();
    renumbered.tier_ids.swap(2, 3);
    assert!(!renumbered.tier_ids_eq(&design), "premise: the ids differ");
    assert_eq!(renumbered, design, "ids are not part of design equality");
    let mut deeper = design;
    deeper.tiers[0].constraint = MeetConstraint::ScaleReference(0.5 + 1e-12);
    for changed in [renumbered, deeper] {
        assert!(matches!(
            stamp.check_source(&changed),
            Err(PreservationViolation::StaleCandidate)
        ));
    }
}

fn identity(options: &OptimizeOptions, config: &OptimizeConfig) -> String {
    scoring_identity(&GemMaterial::diamond(), config, options)
}

/// Changing the small-tilt cutoff or scale changes the portable scoring text of that goal.
#[test]
fn the_active_small_tilt_goal_stamps_its_effective_limits() {
    let config = OptimizeConfig::default();
    let mut options = OptimizeOptions::default();
    let without = identity(&options, &config);
    let stamp = |goal, weight| PatternTerm {
        goal,
        weight,
        request: PatternRequest::screening(),
    };
    for weight in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        options.pattern_term = Some(stamp(PatternGoal::SmallTiltWindow, weight));
        assert_eq!(identity(&options, &config), without, "{weight}");
    }
    options.pattern_term = Some(stamp(PatternGoal::SmallTiltWindow, 1.0));
    let current = identity(&options, &config);
    let limits = format!("/s5:{:08x},{:08x}", 16.0_f32.to_bits(), 15.0_f32.to_bits());
    let previous = current.strip_suffix(&limits).expect("the tilt and scale are named");
    assert!(previous.contains("|pattern:SmallTiltWindow/"));
    let mut current_stamp = stamp_value();
    current_stamp.scoring = current.as_str().into();
    let mut previous_stamp = current_stamp.clone();
    previous_stamp.scoring = previous.into();
    assert_ne!(previous_stamp, current_stamp);
    for expected in [current_stamp, previous_stamp] {
        let wire = serde_json::to_value(&expected).expect("serializes");
        assert_eq!(wire["scoring"].as_str(), Some(&*expected.scoring));
        let replayed: OptimizationProvenance = serde_json::from_value(wire).expect("reads back");
        assert_eq!(replayed, expected);
    }
    for goal in [
        PatternGoal::CenterObserver,
        PatternGoal::CenterEvenness,
        PatternGoal::CenterStatic,
        PatternGoal::FaceSparkle,
        PatternGoal::DarkPocket,
        PatternGoal::Lively,
    ] {
        options.pattern_term = Some(stamp(goal, 1.0));
        assert!(!identity(&options, &config).contains("/s5:"), "{goal:?}");
    }
}

/// A request whose every optional input is switched on, built anew on each call.
fn full_request() -> OptimizeOptions {
    let mut options = OptimizeOptions {
        only_tiers: Some([0, 2].into()),
        vary_anchored: true,
        keep_candidates: 3,
        candidate_separation_deg: Some(0.5),
        min_girdle_fraction: Some(0.5),
        min_girdle_thinnest_fraction: Some(0.4),
        shape_target: Some(ShapeTarget {
            table_percent: Some(55.0),
            crown_to_pavilion: Some(0.4),
            weight: 1.0,
        }),
        look_guard: Some(LookGuard::DEFAULT),
        row_search: Some(RowSearch::DEFAULT),
        look_baseline: LookBaseline::measure_design(&brilliant()).map(Arc::new),
        pattern_term: Some(PatternTerm {
            goal: PatternGoal::Lively,
            weight: 5.0,
            request: PatternRequest::screening(),
        }),
        ..OptimizeOptions::default()
    };
    options.angle_bounds.insert(0, (40.0, 50.0));
    options.anchor_hinges.insert(0, DVec3::new(1.0, 0.0, 0.0));
    assert!(options.look_baseline.is_some(), "the brilliant closes");
    options
}

/// Fails when one active scoring input is left out of the identity.
#[test]
fn each_active_scoring_input_alone_changes_the_identity() {
    let config = OptimizeConfig::default();
    let base = identity(&full_request(), &config);
    assert_eq!(
        identity(&full_request(), &OptimizeConfig::default()),
        base,
        "equal inputs built apart read the same"
    );
    let changes: [fn(&mut OptimizeOptions); 16] = [
        |o| o.only_tiers = Some([0].into()),
        |o| {
            o.angle_bounds.insert(0, (40.0, 51.0));
        },
        |o| {
            o.anchor_hinges.insert(0, DVec3::new(1.0, 0.25, 0.0));
        },
        |o| o.vary_anchored = false,
        |o| o.preservation_policy = PreservationPolicy::RETARGET,
        |o| o.min_girdle_fraction = Some(0.6),
        |o| o.min_girdle_thinnest_fraction = None,
        |o| o.keep_candidates = 4,
        |o| o.candidate_separation_deg = Some(0.75),
        |o| {
            o.shape_target
                .iter_mut()
                .for_each(|t| t.table_percent = Some(56.0));
        },
        |o| {
            o.look_guard
                .iter_mut()
                .for_each(|g| g.share_tolerance = 0.3);
        },
        |o| {
            o.look_guard
                .iter_mut()
                .for_each(|g| g.keep_row_order = false);
        },
        |o| o.row_search = None,
        |o| o.look_baseline = None,
        |o| o.pattern_term.iter_mut().for_each(|t| t.weight = 6.0),
        |o| o.look_guard = None,
    ];
    for (position, change) in changes.into_iter().enumerate() {
        let mut options = full_request();
        change(&mut options);
        assert_ne!(identity(&options, &config), base, "change {position}");
    }
    let quartz = GemMaterial::by_name("Quartz").expect("Quartz resolves");
    assert_ne!(scoring_identity(&quartz, &config, &full_request()), base);
    let mut weighted = config;
    weighted.weights.windowing += 0.5;
    let lit = OptimizeConfig {
        lighting: LightingPreset::Daylight,
        ..config
    };
    for other in [weighted, lit] {
        assert_ne!(identity(&full_request(), &other), base);
    }
}

/// Fails when a lane or start count, a capped or zero candidate
/// count, or an input that cannot change a score enters the identity.
#[test]
fn normalized_and_inactive_inputs_do_not_change_the_identity() {
    let config = OptimizeConfig::default();
    let plain = OptimizeOptions::default();
    let base = identity(&plain, &config);
    let spread = OptimizeConfig {
        starts: 8,
        max_lanes: 3,
        ..config
    };
    assert_eq!(identity(&plain, &spread), base);
    let inactive = |change: fn(&mut OptimizeOptions)| {
        let mut options = OptimizeOptions::default();
        change(&mut options);
        identity(&options, &config)
    };
    let unchanged: [fn(&mut OptimizeOptions); 8] = [
        |o| o.keep_candidates = 0,
        |o| {
            o.shape_target = Some(ShapeTarget {
                table_percent: Some(55.0),
                crown_to_pavilion: None,
                weight: 0.0,
            });
        },
        |o| {
            o.pattern_term = Some(PatternTerm {
                goal: PatternGoal::Lively,
                weight: f32::NAN,
                request: PatternRequest::screening(),
            });
        },
        |o| o.row_search = Some(RowSearch::DEFAULT),
        |o| o.look_baseline = LookBaseline::measure_design(&brilliant()).map(Arc::new),
        |o| o.look_badges = true,
        |o| o.turn_request = Some(Arc::from([0.5_f64])),
        |o| o.preservation_baseline = Some(Arc::new(baseline_of(&bipyramid()))),
    ];
    for (position, change) in unchanged.into_iter().enumerate() {
        assert_eq!(inactive(change), base, "input {position}");
    }
    assert_eq!(
        inactive(|o| o.keep_candidates = MAX_KEPT_CANDIDATES + 40),
        inactive(|o| o.keep_candidates = MAX_KEPT_CANDIDATES)
    );
}
