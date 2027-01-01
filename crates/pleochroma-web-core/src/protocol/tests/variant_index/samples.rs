//! One sample of every message variant, for the wire index table.

use super::*;

fn scene_spec() -> SceneSpec {
    SceneSpec {
        planes: planes_to_data(&StandardGemCuts::standard_round_brilliant()),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.2,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.4,
            0.35,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 4,
        width: 6,
        height: 4,
        hdr_id: None,
    }
}

fn tools() -> Vec<ToolPrimitive> {
    vec![ToolPrimitive::ball(Vec3::new(0.2, 0.32, 0.1), 0.25)]
}

/// The solved tier the score and pattern samples carry.
fn solved_tier_sample() -> SolvedTierData {
    SolvedTierData {
        mast: 1.25,
        strategy: StrategyData::JointGroup,
        detail: "meet solved".to_string(),
    }
}

/// The plan of the angle-sweep samples.
fn sweep_plan() -> SweepPlanData {
    SweepPlanData {
        tier: 5,
        tier_name: "Pavilion Main".to_string(),
        current_deg: -41.0,
        step_deg: 1.0,
        angles: vec![-40.0, -41.0],
        current_row: 1,
    }
}

/// The plan of the two-tier sweep samples.
fn sweep2d_plan() -> Sweep2dPlanData {
    Sweep2dPlanData {
        tier_a: 2,
        tier_a_name: "Crown Main".to_string(),
        current_a_deg: 34.5,
        angles_a: vec![34.0, 34.5],
        step_a_deg: 0.5,
        current_col: 1,
        tier_b: 5,
        tier_b_name: "Pavilion Main".to_string(),
        current_b_deg: -41.0,
        angles_b: vec![-40.5, -41.0],
        step_b_deg: 0.5,
        current_row: 1,
    }
}

/// The `ScoreDesign` sample: a named material, the solved tier and tilt measured.
fn score_design_request() -> SolveRequest {
    SolveRequest::ScoreDesign {
        params: ScoreParams {
            material: MaterialSelectionData {
                name: Some("Quartz".to_string()),
                ..MaterialSelectionData::default()
            },
            solved: Some(vec![solved_tier_sample()]),
            tilt: true,
        },
        custom_materials: Vec::new(),
    }
}

/// The `MeasurePattern` sample: a Baseline, a default material and the maps measured.
fn measure_pattern_request() -> SolveRequest {
    SolveRequest::MeasurePattern {
        params: PatternParams {
            baseline: Some(PatternSubjectData {
                design_toml: String::new(),
                solved: Some(vec![solved_tier_sample()]),
            }),
            material: MaterialSelectionData::default(),
            maps: true,
        },
        custom_materials: Vec::new(),
    }
}

/// The `MeasureTableUp` sample: a named material and the solved tier, tilt not asked for.
fn measure_table_up_request() -> SolveRequest {
    SolveRequest::MeasureTableUp {
        params: ScoreParams {
            material: MaterialSelectionData {
                name: Some("Quartz".to_string()),
                ..MaterialSelectionData::default()
            },
            solved: Some(vec![solved_tier_sample()]),
            tilt: false,
        },
        custom_materials: Vec::new(),
    }
}

/// One sample of every [`SolveRequest`] variant.
pub(super) fn solve_request_samples() -> Vec<SolveRequest> {
    let spec = scene_spec();
    let metrics = MetricsParams::from_scene(&spec);
    let tilt = TiltParams::from_scene(&spec);
    let mut samples = vec![
        SolveRequest::Solve,
        SolveRequest::Optimize {
            params: OptimizeParams::default(),
            custom_materials: Vec::new(),
        },
        SolveRequest::Retarget {
            params: RetargetParams {
                target: MaterialSelectionData::default(),
                crown_fraction: 0.0,
                scale_crown_by_ratio: false,
                crown_follows_pavilion: true,
                mode: RetargetModeData::Shift,
                optimize: OptimizeParams::default(),
            },
            custom_materials: Vec::new(),
        },
        SolveRequest::Metrics {
            params: metrics.clone(),
        },
        SolveRequest::Tilt {
            params: tilt.clone(),
        },
        SolveRequest::BodyColor {
            params: BodyColorParams {
                lch: [0.0; 3],
                path_mm: 0.0,
            },
        },
        SolveRequest::MetricsWithTools {
            params: metrics,
            tools: tools(),
        },
        SolveRequest::TiltWithTools {
            params: tilt,
            tools: tools(),
        },
        SolveRequest::DeepSolve {
            params: DeepSolveParams {
                targets: PrintedTargetsData::default(),
            },
        },
        SolveRequest::AngleSweep {
            params: SweepParams {
                plan: sweep_plan(),
                tilt_average: false,
            },
            custom_materials: Vec::new(),
        },
        SolveRequest::TwoTierSweep {
            params: Sweep2dParams {
                plan: sweep2d_plan(),
                tilt_average: false,
            },
            custom_materials: Vec::new(),
        },
        score_design_request(),
        measure_pattern_request(),
        measure_table_up_request(),
        SolveRequest::PatternColors {
            pattern: template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL),
            path_mm: 7.0,
        },
    ];
    samples.extend(explore_request_samples());
    samples.push(SolveRequest::RoughPlanner(RoughJob::Readout(
        ReadoutRequest {
            model: RoughModel::new(
                RoughBase::Block {
                    x_mm: 10.0,
                    y_mm: 8.0,
                    z_mm: 6.0,
                },
                Vec::new(),
            ),
            specific_gravity: 2.65,
            weighed_ct: None,
            selected_cut: None,
        },
    )));
    samples
}

/// The Design Paths request samples: a look and a run that explores further from a result.
fn explore_request_samples() -> Vec<SolveRequest> {
    vec![
        SolveRequest::ExploreSense {
            params: SenseParams {
                tilt_rating_deg: 30,
                specific_gravity: None,
            },
            custom_materials: Vec::new(),
        },
        SolveRequest::ExplorePaths {
            params: ExploreParams {
                config: ExploreConfig::standard(0),
                options: ExploreOptions::default(),
                further: Some(Box::new(FurtherFrom {
                    result: explored_result_sample(),
                    path: PathId(1),
                })),
                specific_gravity: None,
            },
            custom_materials: Vec::new(),
        },
    ]
}

fn measured_score(value: f64) -> VerificationScore {
    let measured = ObservationCoverage::new(ObservationStatus::Measured, 1, 1);
    VerificationScore {
        proportions: Observation::new(Some(value), measured),
        masts: measured,
    }
}

fn verified_report() -> VerifiedReportData {
    VerifiedReportData {
        initial_score: 0.5,
        score_after_calibration: 0.25,
        final_score: 0.125,
        accepted: true,
        overrides_applied: 2,
        anchor_moves_applied: 1,
        pipeline_runs: 300,
        scores: VerificationScoresData {
            initial: measured_score(0.5),
            calibrated: measured_score(0.25),
            final_score: measured_score(0.125),
        },
    }
}

/// The zeroed figures of the explore samples.
fn figures_sample() -> PathFigures {
    PathFigures {
        table_up: TableUpFigures {
            brilliance_pct: 0.0,
            fire_index: 0.0,
            scintillation_pct: 0.0,
            windowing_pct: 0.0,
            extinction_pct: 0.0,
            doubling_arcmin: 0.0,
            aset: None,
            fire_and_scintillation_measured: false,
            measured: false,
        },
        pattern: PatternFigures::default(),
        pattern_second_grid: PatternFigures::default(),
        dark_pocket_pct: 0.0,
        small_tilt_windowing_pct: None,
        tilt: TiltWindow {
            max_tilt_deg: 30,
            axes: Vec::new(),
        },
        tilt_means: TiltMeans {
            brilliance: 0.0,
            windowing: 0.0,
            extinction: 0.0,
        },
        tilt_rating_range_deg: 30,
        shape: ShapeFigures {
            volumetric_yield: None,
            carat_weight: None,
            depth_pct: None,
            table_width_pct: None,
            crown_height_pct: None,
            pavilion_depth_pct: None,
            girdle_thickness_pct: None,
            facet_count: 0,
            tier_count: 0,
            smallest_facet_area_w2: None,
            smallest_facet_mm: None,
        },
    }
}

/// A stand-in sensing result: no weaknesses and zeroed figures.
fn sensed_sample() -> SenseResult {
    SenseResult {
        inputs: SenseInputs {
            figures: figures_sample(),
            warnings: Vec::new(),
            cut_meets: CutMeets {
                tiers: Vec::new(),
                size: 0.0,
                place: Vec::new(),
            },
            girdle_level: None,
            yield_report: YieldReport {
                volumetric_yield: None,
                mm_per_unit: None,
                finished_volume_mm3: None,
                specific_gravity_used: None,
                carat_weight: None,
                preform_fit: None,
            },
            material: MaterialFacts {
                name: String::new(),
                refractive_index: 0.0,
                critical_angle_deg: 0.0,
                anisotropic: false,
                absorbs: false,
            },
            reference_fire_index: None,
            region_lightness: None,
        },
        weaknesses: Vec::new(),
    }
}

/// A stand-in run result: the base only, no paths.
fn explored_result_sample() -> ExploreResult {
    ExploreResult {
        base: BaseSummary {
            figures: figures_sample(),
            floating: Vec::new(),
            girdle: GirdleState::None,
            tier_count: 0,
            facet_count: 0,
        },
        weaknesses: Vec::new(),
        paths: Vec::new(),
        tried: TriedSummary {
            families: Vec::new(),
        },
        stopped_early: false,
        model_version: 0,
        tilt_rating_range_deg: 30,
        scored_on: ScoredOn::ThisComputer,
        observations: ExploreObservations::default(),
    }
}

/// The two-tier sweep answer sample.
fn two_tier_swept_sample() -> SolveResponse {
    SolveResponse::TwoTierSwept(Sweep2dOutcomeData {
        plan: sweep2d_plan(),
        requested: 4,
        cancelled: false,
        tilt_average: false,
        cells: Vec::new(),
    })
}

/// One measured pattern with figures and maps.
fn measured_pattern_sample() -> MeasuredPatternData {
    MeasuredPatternData {
        trial: PatternFiguresData::default(),
        baseline: None,
        maps: Some(PatternMapsData {
            standard: SideMapsData {
                static_map: vec![1, 2, 3],
                reflection_map: vec![4, 5, 6],
            },
            high_contrast: SideMapsData {
                static_map: vec![7, 8, 9],
                reflection_map: vec![10, 11, 12],
            },
        }),
    }
}

/// One table-up measure with every figure set.
fn table_up_sample() -> TableUpData {
    TableUpData {
        brilliance_pct: 1.0,
        windowing_pct: 2.0,
        extinction_pct: 3.0,
        fire_index: 4.0,
        scintillation_pct: 5.0,
        aset: Some(AsetSharesData {
            red_pct: 6.0,
            green_pct: 7.0,
            blue_pct: 8.0,
            leak_pct: 9.0,
            lost_pct: 10.0,
            contrast: 11.0,
        }),
    }
}

/// One sample of every [`SolveResponse`] variant.
pub(super) fn solve_response_samples() -> Vec<SolveResponse> {
    let mut samples = design_response_samples();
    samples.extend(study_response_samples());
    samples
}

/// The answers about the design itself: solve, optimize, retarget, metrics, curves, color.
fn design_response_samples() -> Vec<SolveResponse> {
    vec![
        SolveResponse::Solved(SolveOutcome {
            solved: None,
            error: None,
            status_text: String::new(),
            status_is_problem: false,
            warnings: Vec::new(),
            planes: Vec::new(),
            too_many_planes: false,
            tier_count: 0,
        }),
        SolveResponse::InvalidDesign {
            message: String::new(),
        },
        SolveResponse::Cancelled,
        SolveResponse::Optimized(OptimizeResultData {
            provenance: None,
            before: [0.0; 3],
            before_score: 0.0,
            before_yield_loss_pct: 0.0,
            after: [0.0; 3],
            after_score: 0.0,
            after_yield_loss_pct: 0.0,
            evaluations: 0,
            changes: Vec::new(),
            cancelled: false,
            polish_evaluations: 0,
            polish_improvement: 0.0,
            material_note: None,
            keep_look: false,
            look_label: None,
            look_lines: Vec::new(),
        }),
        SolveResponse::AnalysisFailed {
            message: String::new(),
            missing_anchor: false,
        },
        SolveResponse::Retargeted(RetargetResultData::default()),
        SolveResponse::Metrics(MetricsResultData {
            brilliance_pct: 0.0,
            fire_index: 0.0,
            scintillation_pct: 0.0,
            windowing_pct: 0.0,
            extinction_pct: 0.0,
            scored_under: ScoredUnder::Preset(0),
            doubling_arcmin: 0.0,
            aset: None,
            measurement: MeasurementData::Measured,
            fire_measured: false,
            scintillation_measured: false,
            active_energy: None,
            budget: None,
            appearance: None,
            ladder: None,
            head_deg: None,
            table_up: false,
        }),
        SolveResponse::TiltCurves(TiltResultData {
            axes: Vec::new(),
            tilt_to_window_state: TiltToWindowStateData::Unavailable,
            tilt_to_window_deg: None,
        }),
        SolveResponse::BodyColor(BodyColorResultData {
            lch: [0.0; 3],
            path_mm: 0.0,
            delta_e: 0.0,
            reachable: false,
            bands: Vec::new(),
            triple: [0.0; 3],
            swatches: Vec::new(),
        }),
    ]
}

/// The answers of the studies: deep solve, sweeps, patterns, exploring, the rough planner.
fn study_response_samples() -> Vec<SolveResponse> {
    vec![
        SolveResponse::DeepSolved(DeepSolveResultData {
            solved: Vec::new(),
            baseline: Vec::new(),
            report: verified_report(),
        }),
        SolveResponse::AngleSwept(SweepOutcomeData {
            tier: 5,
            tier_name: "Pavilion Main".to_string(),
            current_deg: -41.0,
            requested: 2,
            cancelled: false,
            tilt_average: false,
            rows: Vec::new(),
        }),
        two_tier_swept_sample(),
        SolveResponse::DesignScored(ScoredDesignData {
            metrics: None,
            profiles: None,
        }),
        SolveResponse::PatternMeasured(Some(measured_pattern_sample())),
        SolveResponse::PatternColors(Some(template(
            TemplateId::Watermelon,
            PatternAxis::TABLE_NORMAL,
        ))),
        SolveResponse::ExploreSensed(Box::new(SensedData {
            sense: sensed_sample(),
        })),
        SolveResponse::ExploredPaths(Box::new(ExploredData {
            result: explored_result_sample(),
            base_masts: None,
            path_masts: Vec::new(),
        })),
        SolveResponse::TableUpMeasured(Some(table_up_sample())),
        SolveResponse::RoughPlanner(RoughAnswer::Refitted(None)),
    ]
}

/// One sample of every [`ToWorker`] variant.
pub(super) fn to_worker_samples() -> Vec<ToWorker> {
    let spec = scene_spec();
    vec![
        ToWorker::Init {
            protocol_version: PROTOCOL_VERSION,
            role: WorkerRole::Render,
            worker_index: 0,
        },
        ToWorker::SetScene {
            scene_id: 9,
            spec: spec.clone(),
        },
        ToWorker::HdrMap {
            id: 3,
            bytes: vec![1, 2, 3, 255],
        },
        ToWorker::ClearHdr,
        ToWorker::TraceChunk {
            scene_id: 9,
            first_pixel: 1,
            stride: 4,
            sample_offset: 17,
            spp: 8,
        },
        ToWorker::Solve {
            job_id: 5,
            design_toml: String::new(),
            request: SolveRequest::Solve,
        },
        ToWorker::Cancel { job_id: 5 },
        ToWorker::Picture {
            scene_id: 9,
            sample_count: 64,
            sums: vec![[1.0, 2.5, -0.0]],
            kind: PictureKind::DenoisedLive,
        },
        ToWorker::WatchCancel {
            job_id: 5,
            url: "blob:x".to_string(),
        },
        ToWorker::GpuCompile {
            class: 1,
            kernels: vec!["a".to_string()],
            soft_ms: 10,
            hard_ms: 20,
        },
        ToWorker::TraceFullPass {
            scene_id: 9,
            pass_id: 3,
            sample_offset: 17,
            spp: 8,
        },
        ToWorker::SetGeometryScene {
            scene_id: 9,
            spec,
            tools: tools(),
        },
        ToWorker::SetEngine {
            scene_id: 9,
            engine: EngineSpec {
                engine: RenderEngine::RayTraced,
                ray: RayOptions {
                    aa_taps: 8,
                    fire: true,
                },
            },
        },
        ToWorker::SetEffects {
            scene_id: 5,
            effects: EffectsSpec::default(),
        },
        ToWorker::OpticalTile {
            serial: 4,
            camera: [0.6, 0.35, 4.2, 0.0, 0.0, 0.0],
            projection: [48, 36],
            tile: [0, 12, 48, 12],
            samples: 1,
            want_fire: true,
            want_scintillation: false,
        },
        ToWorker::PatternStack { serial: 6 },
    ]
}
