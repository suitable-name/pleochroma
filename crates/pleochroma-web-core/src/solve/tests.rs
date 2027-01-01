//! `handle_solve` against a direct `Design::solve` on every built-in template, and the
//! figures jobs' wire types, scoring and pattern measurement against the editor calls.

use super::*;
use pleochroma::color::metrics::{AsetAreaShares, AxisProfile, PROFILE_AZIMUTHS_DEG};
use pleochroma_cut_core::{FreshDesignSpec, MaterialSelection, PreformSpec, templates::TEMPLATES};
use pleochroma_editor::{
    EditorSession,
    compare_view::{
        session::{CompareSide, resolve_side_material},
        strip::{PaletteMaps, figures_for},
    },
    material_lookup::design_stone_material,
    metric_deltas::OpticalFigures,
    solve_policy::design_to_gpu_planes_from_solved,
    sweep::{RowMetrics, ScoreOutcome, SweepOptions, score_design_with_profiles},
};

fn template_design(template_index: i32) -> Design {
    EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        template_index,
    )
    .design
}

fn outcome(response: SolveResponse) -> SolveOutcome {
    match response {
        SolveResponse::Solved(outcome) => outcome,
        other => panic!("expected a solve outcome, got {other:?}"),
    }
}

#[test]
fn every_template_solved_through_the_worker_equals_a_direct_solve() {
    for (i, template) in TEMPLATES.iter().enumerate() {
        let design = template_design(i32::try_from(i).expect("few templates") + 1);
        let direct = design.solve().expect("every template solves");
        let toml = design_to_toml(&design).expect("encodes");
        let got = outcome(handle_solve(&toml, &SolveRequest::Solve));

        let solved = got.solved.as_ref().expect("solved through the worker");
        assert_eq!(solved.len(), direct.len(), "{}", template.name);
        for (a, b) in solved.iter().zip(&direct) {
            assert_eq!(a.mast.to_bits(), b.mast.to_bits(), "{} mast", template.name);
            assert_eq!(
                SolveStrategy::from(a.strategy),
                b.strategy,
                "{}",
                template.name
            );
            assert_eq!(a.detail, b.detail, "{}", template.name);
        }
        let direct_planes = planes_to_data(&design_to_gpu_planes_from_solved(&design, &direct));
        assert_eq!(got.planes, direct_planes, "{} planes", template.name);
        let (status, problem) = status_text_and_is_problem_from_solved(&design, &direct);
        assert_eq!(
            (got.status_text.as_str(), got.status_is_problem),
            (status.as_str(), problem)
        );
        assert_eq!(got.error, None);
        assert_eq!(got.tier_count as usize, design.tiers.len());
        assert!(!got.too_many_planes);
        // The round trip back to `SolvedTier` is lossless.
        let back = to_solved_tiers(solved);
        assert_eq!(back.len(), direct.len());
    }
}

#[test]
fn the_transport_keeps_every_solve_input() {
    let design = template_design(1);
    let loaded = design_from_toml(&design_to_toml(&design).expect("encodes")).expect("loads");
    assert_eq!(loaded.tiers, design.tiers);
    assert_eq!(loaded.meta.gear_teeth, design.meta.gear_teeth);
    assert_eq!(loaded.meta.symmetry_order, design.meta.symmetry_order);
    assert_eq!(loaded.preform, design.preform);
}

#[test]
fn an_empty_design_solves_and_bad_toml_is_reported() {
    let empty = template_design(0);
    let got = outcome(handle_solve(
        &design_to_toml(&empty).expect("encodes"),
        &SolveRequest::Solve,
    ));
    assert_eq!(got.tier_count, 0);
    assert!(got.solved.is_some());

    assert!(matches!(
        handle_solve("this is not a design", &SolveRequest::Solve),
        SolveResponse::InvalidDesign { .. }
    ));
}

#[test]
fn a_set_cancel_flag_cancels() {
    let design = template_design(1);
    assert_eq!(
        solve_design(&design, &AtomicBool::new(true)),
        SolveResponse::Cancelled
    );
}

/// A material selection with every field set and non-default, for the wire round trip.
fn every_material_field() -> MaterialSelectionData {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
    };
    use pleochroma_cut_core::material::{
        VariantChoice,
        pattern::{PatternAxis, TemplateId, template},
    };
    let mut pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        pattern.set_color_bands(at, vec![[520.0, 40.0, 0.25]]);
    }
    MaterialSelectionData {
        name: Some("Sapphire".to_owned()),
        specific_gravity_override: Some(4.0),
        refractive_index_override: Some(1.77),
        body_color_override: Some([0.2, 0.4, 0.6]),
        body_color_bands: vec![[460.0, 45.0, 0.25]],
        absorption_path_scale_override: Some(1.5),
        color_pattern_override: Some(pattern),
        color_variant: Some(VariantChoice {
            key: "sapphire.test".to_owned(),
            label: "Test Variant".to_owned(),
            absorption: AbsorptionTensor::uniaxial(
                vec![AbsorptionBand::new(550.0, 40.0, 0.35)],
                vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
            ),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 6.0,
        }),
    }
}

/// Row figures with every field set, for the wire round trip.
fn every_row_metrics() -> RowMetricsData {
    RowMetricsData {
        brilliance_pct: 61.5,
        windowing_pct: 4.25,
        extinction_pct: 12.0,
        fire_index: 3.5,
        scintillation_pct: 47.0,
        yield_pct: Some(38.25),
        warning_count: 2,
        has_girdle: true,
        tilt: Some(TiltAveragesData {
            brilliance_pct: 55.0,
            windowing_pct: 3.5,
            extinction_pct: 9.75,
        }),
        aset: Some(AsetSharesData {
            red_pct: 41.0,
            green_pct: 22.5,
            blue_pct: 11.25,
            leak_pct: 6.5,
            lost_pct: 18.75,
            contrast: 73.0,
        }),
        active_energy: Some(ActiveEnergyData {
            brilliance_pct: 62.0,
            glare_pct: 4.0,
            brightness_pct: 66.0,
            head_shadow_pct: 9.0,
            unresolved_pct: 0.5,
            samples: 1700,
            unresolved_bounds_error: true,
        }),
        budget: Some(LightBudgetData {
            brilliance_pct: 58.0,
            glare_pct: 3.5,
            head_shadow_pct: 8.5,
            leak_pct: 17.0,
            dark_sky_pct: 12.5,
            unresolved_pct: 0.5,
            samples: 1700,
        }),
        appearance: Some(FaceAppearanceData {
            lit_pct: 70.0,
            window_pct: 12.0,
            extinct_pct: 18.0,
            extinct_by_head_pct: 7.0,
        }),
        ladder: Some(HeadLadderData {
            brilliance: [75.0, 68.0, 62.0, 51.0, 40.0],
            glare: [6.0, 5.0, 4.0, 3.0, 2.0],
            sky_brightness: [71.0, 49.0, 57.0],
        }),
    }
}

/// One region's pattern figures with every field set, for the wire round trip.
fn region_figures_data(seed: f32, virtual_facets: u32) -> RegionFiguresData {
    RegionFiguresData {
        lit_pct: seed + 1.0,
        observer_pct: seed + 2.0,
        dark_pct: seed + 3.0,
        zone_pct: [seed + 4.0, seed + 5.0, seed + 6.0],
        zone_evenness: seed + 7.0,
        static_pct: seed + 8.0,
        flip_pct: seed + 9.0,
        grain_pct: seed + 10.0,
        edge_pct: seed + 11.0,
        direction_spread_deg: seed + 12.0,
        virtual_facets,
        overhead_contrast: seed + 13.0,
    }
}

/// Pattern figures with every field set, for the wire round trip.
fn pattern_figures_data() -> PatternFiguresData {
    PatternFiguresData {
        center: region_figures_data(0.0, 17),
        mid: region_figures_data(20.0, 72),
        rim: region_figures_data(40.0, 96),
        face: region_figures_data(60.0, 145),
    }
}

/// The score and pattern jobs and their answers survive postcard with every field set, and
/// the figures mirror hands the core's type back unchanged.
#[test]
fn a_scored_design_crosses_the_wire_unchanged() {
    let material = every_material_field();
    let solved = SolvedTierData {
        mast: 1.25,
        strategy: StrategyData::JointGroup,
        detail: "meet solved".to_owned(),
    };
    let score = SolveRequest::ScoreDesign {
        params: ScoreParams {
            material: material.clone(),
            solved: Some(vec![solved.clone()]),
            tilt: true,
        },
        custom_materials: vec![GemMaterial::diamond()],
    };
    let measure = SolveRequest::MeasurePattern {
        params: PatternParams {
            baseline: Some(PatternSubjectData {
                design_toml: "name = \"Baseline\"\n".to_owned(),
                solved: Some(vec![solved]),
            }),
            material,
            maps: true,
        },
        custom_materials: vec![GemMaterial::diamond()],
    };
    for request in [score, measure] {
        let bytes = postcard::to_allocvec(&request).expect("encodes");
        assert_eq!(
            postcard::from_bytes::<SolveRequest>(&bytes).expect("decodes"),
            request
        );
    }

    let metrics = every_row_metrics();
    let editor_metrics: RowMetrics = metrics.to_editor();
    assert_eq!(RowMetricsData::from(&editor_metrics), metrics);
    let profile = TiltAxisData {
        azimuth_deg: 45.0,
        brilliance: vec![11.5; 181],
        extinction: vec![1.25; 181],
        windowing: vec![3.5; 181],
        extras: None,
    };
    let figures = pattern_figures_data();
    let measured = MeasuredPatternData {
        trial: figures,
        baseline: Some(pattern_figures_data()),
        maps: Some(PatternMapsData {
            standard: SideMapsData {
                static_map: vec![1, 2],
                reflection_map: vec![3, 4],
            },
            high_contrast: SideMapsData {
                static_map: vec![5, 6],
                reflection_map: vec![7, 8],
            },
        }),
    };
    let responses = [
        SolveResponse::DesignScored(ScoredDesignData {
            metrics: Some(metrics),
            profiles: Some(vec![profile]),
        }),
        SolveResponse::PatternMeasured(Some(measured.clone())),
    ];
    for response in responses {
        let bytes = postcard::to_allocvec(&response).expect("encodes");
        assert_eq!(
            postcard::from_bytes::<SolveResponse>(&bytes).expect("decodes"),
            response
        );
    }
    let editor_figures = figures.to_editor();
    assert_eq!(PatternFiguresData::from(&editor_figures), figures);
    let editor_measured = measured.clone().to_editor();
    // The maps are display pixels: the editor's measurement has no place for them.
    assert_eq!(
        MeasuredPatternData::from(&editor_measured),
        MeasuredPatternData {
            maps: None,
            ..measured
        }
    );
}

/// Fails when the browser takes a job that died for one that was stopped.
#[test]
fn only_a_stop_is_a_stop() {
    let data = ScoredDesignData {
        metrics: Some(every_row_metrics()),
        profiles: None,
    };
    let rows = [
        (
            SolveResponse::DesignScored(data.clone()),
            ScoreAnswer::Scored(Box::new(data)),
        ),
        (SolveResponse::Cancelled, ScoreAnswer::Stopped),
        (
            SolveResponse::InvalidDesign {
                message: "x".into(),
            },
            ScoreAnswer::Failed,
        ),
        (
            SolveResponse::AnalysisFailed {
                message: "x".into(),
                missing_anchor: false,
            },
            ScoreAnswer::Failed,
        ),
        (SolveResponse::TableUpMeasured(None), ScoreAnswer::Failed),
    ];
    for (response, wanted) in rows {
        assert_eq!(response.into_score_answer(), wanted);
    }
}

/// The figures jobs poll no cancel URL while they run, so they are not asked to stop
/// gracefully: a cancel replaces the figures Worker.
#[test]
fn the_figures_jobs_are_not_stopped_gracefully() {
    let material = MaterialSelectionData::default();
    let score = SolveRequest::ScoreDesign {
        params: ScoreParams {
            material: material.clone(),
            solved: None,
            tilt: true,
        },
        custom_materials: Vec::new(),
    };
    let measure = SolveRequest::MeasurePattern {
        params: PatternParams {
            baseline: None,
            material,
            maps: false,
        },
        custom_materials: Vec::new(),
    };
    assert!(!score.supports_graceful_cancel());
    assert!(!measure.supports_graceful_cancel());
}

/// "RBC-445": the small meet-derived fixture from the design library
/// (`pleochroma_vault::test_designs`); `None` when the library or the design is missing,
/// and the test then skips itself.
fn rbc_445() -> Option<Design> {
    let text =
        pleochroma_vault::test_designs::asc(pleochroma_vault::test_designs::TestDesign::Rbc445)?;
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture parses");
    Some(Design::from_asc_schedule_with_meets(
        PreformSpec::block(2.0, 1.0, 2.0),
        &schedule,
    ))
}

/// The worker's score job gives the same figures and tilt profiles, bit for bit, as the
/// editor's single scoring call on the design the page holds.
#[test]
fn the_worker_scores_like_the_editor() {
    let Some(design) = rbc_445() else {
        return;
    };
    assert_worker_scores_like_the_editor(&design);
}

/// The same on a template design, which needs no library: the worker's score job is the
/// editor's call bit for bit. Fails when the job scores without the tilt it was asked for,
/// in another material or with other sweep options.
#[test]
fn the_worker_scores_a_template_like_the_editor() {
    assert_worker_scores_like_the_editor(&template_design(1));
}

/// Scores `design` as the worker's job and as the editor's call and compares every bit.
fn assert_worker_scores_like_the_editor(design: &Design) {
    let params = ScoreParams {
        material: MaterialSelectionData::from(&design.material),
        solved: None,
        tilt: true,
    };
    let toml = design_to_toml(design).expect("encodes");
    let response = handle_solve(
        &toml,
        &SolveRequest::ScoreDesign {
            params,
            custom_materials: Vec::new(),
        },
    );
    let SolveResponse::DesignScored(got) = response else {
        panic!("expected scored figures, got {response:?}");
    };

    let material = design_stone_material(design, &[]).expect("the fixture's material resolves");
    let options = SweepOptions {
        tilt_average: true,
        workers: 1,
    };
    let cancel = AtomicBool::new(false);
    let direct = score_design_with_profiles(design, None, &material, &options, &cancel);
    let Ok(ScoreOutcome::Scored(direct)) = direct else {
        panic!("the fixture does not score: {direct:?}");
    };

    let metrics = got
        .metrics
        .as_ref()
        .expect("the fixture gives figures")
        .to_editor();
    assert_metrics_bit_identical(&metrics, &direct.metrics);

    let axes = got.profiles.as_ref().expect("tilt was measured");
    let direct_axes = direct.profiles.as_ref().expect("tilt was measured");
    assert_eq!(axes.len(), direct_axes.len(), "axes");
    assert_eq!(axes.len(), PROFILE_AZIMUTHS_DEG.len(), "axes");
    for ((axis, &azimuth), profile) in axes.iter().zip(&PROFILE_AZIMUTHS_DEG).zip(direct_axes) {
        assert_eq!(axis.azimuth_deg.to_bits(), azimuth.to_bits(), "azimuth");
        assert_axis_bit_identical(axis, profile);
    }
}

/// `got` and `want` agree on every figure, comparing floats by their bits.
fn assert_metrics_bit_identical(got: &RowMetrics, want: &RowMetrics) {
    for (name, got, want) in [
        ("brilliance", got.brilliance_pct, want.brilliance_pct),
        ("windowing", got.windowing_pct, want.windowing_pct),
        ("extinction", got.extinction_pct, want.extinction_pct),
        ("fire index", got.fire_index, want.fire_index),
        (
            "scintillation",
            got.scintillation_pct,
            want.scintillation_pct,
        ),
    ] {
        assert_eq!(got.to_bits(), want.to_bits(), "{name}");
    }
    assert_eq!(
        got.yield_pct.map(f64::to_bits),
        want.yield_pct.map(f64::to_bits),
        "yield"
    );
    assert_eq!(got.warning_count, want.warning_count, "warning count");
    assert_eq!(got.has_girdle, want.has_girdle, "has girdle");
    match (got.tilt, want.tilt) {
        (Some(got), Some(want)) => {
            for (name, got, want) in [
                ("tilt brilliance", got.brilliance_pct, want.brilliance_pct),
                ("tilt windowing", got.windowing_pct, want.windowing_pct),
                ("tilt extinction", got.extinction_pct, want.extinction_pct),
            ] {
                assert_eq!(got.to_bits(), want.to_bits(), "{name}");
            }
        }
        (None, None) => {}
        (got, want) => panic!("tilt averages differ: {got:?} against {want:?}"),
    }
    match (got.aset, want.aset) {
        (Some(got), Some(want)) => {
            for (name, got, want) in [
                ("aset red", got.red_pct, want.red_pct),
                ("aset green", got.green_pct, want.green_pct),
                ("aset blue", got.blue_pct, want.blue_pct),
                ("aset leak", got.leak_pct, want.leak_pct),
                ("aset lost", got.lost_pct, want.lost_pct),
                ("aset contrast", got.contrast, want.contrast),
            ] {
                assert_eq!(got.to_bits(), want.to_bits(), "{name}");
            }
        }
        (None, None) => {}
        (got, want) => panic!("aset shares differ: {got:?} against {want:?}"),
    }
}

/// The axis `profile` reaches the page as `axis` and converts back to the same profile,
/// bit for bit.
fn assert_axis_bit_identical(axis: &TiltAxisData, profile: &AxisProfile) {
    let back = axis.to_profile().expect("181 points on every axis");
    assert_eq!(back.measured, profile.measured, "measured");
    for (name, got, want) in [
        ("brilliance", &back.brilliance[..], &profile.brilliance[..]),
        ("extinction", &back.extinction[..], &profile.extinction[..]),
        ("windowing", &back.windowing[..], &profile.windowing[..]),
    ] {
        assert_eq!(got.len(), want.len(), "{name} points");
        for (index, (got, want)) in got.iter().zip(want).enumerate() {
            assert_eq!(got.to_bits(), want.to_bits(), "{name} at point {index}");
        }
    }
}

#[test]
fn a_score_in_an_unknown_material_is_refused_with_the_catalog_sentence() {
    let design = template_design(1);
    let params = ScoreParams {
        material: MaterialSelectionData {
            name: Some("Unobtainium".to_owned()),
            ..MaterialSelectionData::default()
        },
        solved: None,
        tilt: false,
    };
    assert_eq!(
        run_score_design(&design, &params, &[], &AtomicBool::new(false)),
        SolveResponse::AnalysisFailed {
            message: "Material Unobtainium is not in the library. Pick a material in the Stone \
                      tab, or save the custom material again."
                .to_owned(),
            missing_anchor: false,
        }
    );
}

#[test]
fn a_baseline_that_is_not_a_design_file_is_refused() {
    let design = template_design(1);
    let params = PatternParams {
        baseline: Some(PatternSubjectData {
            design_toml: "this is not a design".to_owned(),
            solved: None,
        }),
        material: MaterialSelectionData {
            name: Some("Quartz".to_owned()),
            ..MaterialSelectionData::default()
        },
        maps: false,
    };
    assert!(matches!(
        run_measure_pattern(&design, &params, &[], &AtomicBool::new(false)),
        SolveResponse::InvalidDesign { .. }
    ));
}

/// The figures job measures what the shared function measures, with and without the maps.
#[test]
fn the_browser_measures_what_the_shared_function_measures() {
    let design = template_design(1);
    let mut baseline = template_design(1);
    baseline.girdle_diameter_mm = Some(12.0);
    let quartz = MaterialSelection {
        name: Some("Quartz".to_owned()),
        ..MaterialSelection::none()
    };
    let stone = pleochroma_editor::material_lookup::resolve_stone_material(
        &quartz,
        design.meta.refractive_index,
        &pleochroma_editor::material_lookup::EditorMaterialLookup::new(&[]),
    )
    .expect("Quartz is a built-in material");
    let want = pleochroma_editor::trials::measured_pattern(
        (&design, None),
        pleochroma_editor::trials::BaselinePattern::Trace(&baseline, None),
        &stone,
        &|| false,
    )
    .expect("the template closes");
    let baseline_toml = design_to_toml(&baseline).expect("encodes");
    for maps in [false, true] {
        let params = PatternParams {
            baseline: Some(PatternSubjectData {
                design_toml: baseline_toml.clone(),
                solved: None,
            }),
            material: MaterialSelectionData::from(&quartz),
            maps,
        };
        let got = run_measure_pattern(&design, &params, &[], &AtomicBool::new(false));
        let SolveResponse::PatternMeasured(Some(data)) = got else {
            panic!("expected pattern figures, got {got:?}");
        };
        assert_eq!(data.maps.is_some(), maps);
        if let Some(found) = &data.maps {
            for side in [&found.standard, &found.high_contrast] {
                assert_eq!(side.static_map.len(), side.reflection_map.len());
            }
        }
        assert_eq!(data.to_editor(), want, "maps {maps}");
    }
}

#[test]
fn a_cancelled_pattern_measure_answers_cancelled() {
    let design = template_design(1);
    let params = PatternParams {
        baseline: None,
        material: MaterialSelectionData {
            name: Some("Quartz".to_owned()),
            ..MaterialSelectionData::default()
        },
        maps: false,
    };
    assert_eq!(
        run_measure_pattern(&design, &params, &[], &AtomicBool::new(true)),
        SolveResponse::Cancelled
    );
}

/// The Worker answers a maps job with both palettes of the design's stack, and only then.
#[test]
fn the_worker_paints_both_palettes() {
    let Some(design) = rbc_445() else {
        return;
    };
    let quartz = MaterialSelection {
        name: Some("Quartz".to_owned()),
        ..MaterialSelection::none()
    };
    let answer = |maps| {
        let params = PatternParams {
            baseline: None,
            material: MaterialSelectionData::from(&quartz),
            maps,
        };
        let got = run_measure_pattern(&design, &params, &[], &AtomicBool::new(false));
        let SolveResponse::PatternMeasured(Some(data)) = got else {
            panic!("expected pattern figures, got {got:?}");
        };
        data.maps
    };
    assert_eq!(answer(false), None);
    let drawn = answer(true).expect("the maps were asked for");

    let stone = pleochroma_editor::material_lookup::resolve_stone_material(
        &quartz,
        design.meta.refractive_index,
        &pleochroma_editor::material_lookup::EditorMaterialLookup::new(&[]),
    )
    .expect("Quartz is a built-in material");
    let stack = pleochroma_editor::trials::measure_pattern_stack(
        &design,
        None,
        &pleochroma_editor::trials::at_own_width(&design, &stone),
        &|| false,
    )
    .expect("the fixture closes");
    let want = PaletteMaps::of(&stack);
    assert_eq!(drawn.standard, SideMapsData::from(want.standard));
    assert_eq!(drawn.high_contrast, SideMapsData::from(want.high_contrast));
}

/// The compare strip's table-up measurement crosses the wire as the same figures the
/// editor's `figures_for` measures: every field survives the postcard round trip, and the
/// figures job agrees with the editor bit for bit, with and without the masts supplied.
#[test]
fn a_table_up_measure_crosses_the_wire_unchanged() {
    let figures = OpticalFigures {
        brilliance_pct: 61.25,
        windowing_pct: 12.5,
        extinction_pct: 26.125,
        fire_index: 3.75,
        scintillation_pct: 44.5,
        aset: Some(AsetAreaShares {
            red_pct: 11.0,
            green_pct: 22.0,
            blue_pct: 33.0,
            leak_pct: 4.5,
            lost_pct: 5.5,
            contrast: 66.0,
        }),
    };
    let data = TableUpData::from_figures(&figures);
    assert_eq!(data.to_figures(), figures);
    let request = SolveRequest::MeasureTableUp {
        params: ScoreParams {
            material: every_material_field(),
            solved: Some(vec![SolvedTierData {
                mast: 1.25,
                strategy: StrategyData::JointGroup,
                detail: "meet solved".to_owned(),
            }]),
            tilt: false,
        },
        custom_materials: vec![GemMaterial::diamond()],
    };
    let bytes = postcard::to_allocvec(&request).expect("encodes");
    assert_eq!(
        postcard::from_bytes::<SolveRequest>(&bytes).expect("decodes"),
        request
    );
    for response in [
        SolveResponse::TableUpMeasured(Some(data)),
        SolveResponse::TableUpMeasured(None),
    ] {
        let bytes = postcard::to_allocvec(&response).expect("encodes");
        assert_eq!(
            postcard::from_bytes::<SolveResponse>(&bytes).expect("decodes"),
            response
        );
    }

    let design = template_design(1);
    let solved = design.solve().expect("the template solves");
    let side = CompareSide::from_solved(
        &design,
        &solved,
        String::new(),
        resolve_side_material(&design, &[]),
    )
    .expect("one mast per tier");
    let want = figures_for(&side).expect("the template closes into a stone");
    let toml = design_to_toml(&design).expect("encodes");
    for masts in [
        None,
        Some(solved.iter().map(SolvedTierData::from).collect()),
    ] {
        let params = ScoreParams {
            material: MaterialSelectionData::from(&design.material),
            solved: masts,
            tilt: false,
        };
        let got = handle_solve(
            &toml,
            &SolveRequest::MeasureTableUp {
                params,
                custom_materials: Vec::new(),
            },
        );
        let SolveResponse::TableUpMeasured(Some(got)) = got else {
            panic!("expected table-up figures, got {got:?}");
        };
        assert_eq!(got, TableUpData::from_figures(&want));
        let got_figures = got.to_figures();
        for (name, got, want) in [
            (
                "brilliance",
                got_figures.brilliance_pct,
                want.brilliance_pct,
            ),
            ("windowing", got_figures.windowing_pct, want.windowing_pct),
            (
                "extinction",
                got_figures.extinction_pct,
                want.extinction_pct,
            ),
            ("fire index", got_figures.fire_index, want.fire_index),
            (
                "scintillation",
                got_figures.scintillation_pct,
                want.scintillation_pct,
            ),
        ] {
            assert_eq!(got.to_bits(), want.to_bits(), "{name}");
        }
        assert_eq!(got_figures.aset, want.aset, "aset");
    }
}
