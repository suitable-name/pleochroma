//! The solve messages and the pinned material and effects records.

use super::*;

/// A `CustomMaterialSpec` carrying a `color_recipe`, pinned like the messages above:
/// the name is a length-prefixed string, each `f64` eight little-endian bytes, an
/// `Option` a 0/1 tag before its payload, `recipe_json` a length-prefixed string and
/// `fallback_rgb` a fixed array without a length. It travels inside
/// `SceneSpec::custom_materials`, so a change here is a protocol change too. The trailing
/// crystal system, optical character, biaxial delta and per-ray rows are empty or `None`
/// (one `00` byte each).
#[test]
fn custom_material_with_color_recipe_wire_format_is_pinned() {
    let spec = crate::scene::CustomMaterialSpec {
        name: "Ruby".to_string(),
        mean_ri: 1.5,
        dispersion_delta: 0.25,
        birefringence_delta: 0.0,
        absorption_rgb: Some([0.5, 1.0, 2.0]),
        color_recipe: Some(pleochroma_formats::native::ColorRecipeDto {
            recipe_json: "{}".to_string(),
            fallback_rgb: [0.5, 1.0, 2.0],
        }),
        absorption_bands: Vec::new(),
        crystal_system: String::new(),
        optical_character: String::new(),
        biaxial_delta_beta_alpha: None,
        absorption_ray_bands: None,
    };
    // "Ruby" = 04 + 4 bytes; 1.5, 0.25, 0.0 as f64; Some = 01 then [0.5, 1.0, 2.0];
    // Some = 01, "{}" = 02 7B 7D, then fallback_rgb [0.5, 1.0, 2.0]; no bands = 00; the two
    // empty names = 00 00; no biaxial delta = 00; no per-ray rows = 00.
    assert_eq!(
        hex(&postcard::to_allocvec(&spec).expect("encodes")),
        "04 52 75 62 79 00 00 00 00 00 00 F8 3F 00 00 00 00 00 00 D0 3F 00 00 00 00 00 00 00 00 01 00 00 00 00 00 00 E0 3F 00 00 00 00 00 00 F0 3F 00 00 00 00 00 00 00 40 01 02 7B 7D 00 00 00 00 00 00 E0 3F 00 00 00 00 00 00 F0 3F 00 00 00 00 00 00 00 40 00 00 00 00 00"
    );
}

#[test]
fn the_optimize_and_retarget_messages_round_trip() {
    for message in [
        ToWorker::Solve {
            job_id: 6,
            design_toml: "[design]".to_string(),
            request: SolveRequest::Optimize {
                params: OptimizeParams {
                    only_tiers: Some(vec![1, 4]),
                    ..OptimizeParams::default()
                },
                custom_materials: vec![pleochroma::optics::materials::GemMaterial::new_custom(
                    "Garnet 1.74",
                    1.74,
                    0.024,
                    0.0,
                    [0.1, 0.0, 0.2],
                )],
            },
        },
        ToWorker::Solve {
            job_id: 7,
            design_toml: "[design]".to_string(),
            request: SolveRequest::Retarget {
                params: RetargetParams {
                    target: MaterialSelectionData {
                        name: Some("Quartz".to_string()),
                        refractive_index_override: Some(1.55),
                        ..MaterialSelectionData::default()
                    },
                    crown_fraction: 0.5,
                    scale_crown_by_ratio: true,
                    crown_follows_pavilion: false,
                    mode: RetargetModeData::Optimize,
                    optimize: OptimizeParams::default(),
                },
                custom_materials: Vec::new(),
            },
        },
    ] {
        round_trip_to(&message);
    }
}

#[test]
fn the_optimize_and_retarget_answers_round_trip() {
    // Built through `From<&AnchorChange>`: `solve::analysis` is private, so the wire type
    // itself is not nameable here.
    let anchor = pleochroma_editor::retarget::AnchorChange {
        tier_index: 2,
        old_mast: 0.6,
        new_mast: 0.625,
    };
    for message in [
        FromWorker::SolveResult {
            job_id: 6,
            response: Box::new(SolveResponse::Optimized(OptimizeResultData {
                provenance: None,
                before: [1.0, 2.0, 3.0],
                before_score: 4.5,
                before_yield_loss_pct: 30.0,
                after: [0.5, 2.5, 3.5],
                after_score: 4.0,
                after_yield_loss_pct: 31.0,
                evaluations: 42,
                changes: vec![AngleChangeData {
                    index: 3,
                    from_deg: 40.75,
                    to_deg: 41.0,
                }],
                cancelled: false,
                polish_evaluations: 5,
                polish_improvement: 0.25,
                material_note: Some("Guessed from the refractive index 1.54".to_string()),
                keep_look: true,
                look_label: Some("Look changed".to_string()),
                look_lines: vec!["Table +9 points".to_string()],
            })),
            elapsed_ms: 900.0,
        },
        FromWorker::SolveResult {
            job_id: 7,
            response: Box::new(SolveResponse::Retargeted(RetargetResultData {
                rows: vec![RetargetRowData {
                    tier_index: 2,
                    block: BlockData::Pavilion,
                    name: "P1".to_string(),
                    old_angle: -40.75,
                    new_angle: -42.0,
                    margin_deg: 1.5,
                    risk: RiskData::Marginal,
                }],
                notes: vec!["note".to_string()],
                solve_error: String::new(),
                anchors: std::iter::once(&anchor).map(Into::into).collect(),
                validity_headline: "Valid: girdle 6.0 % (was 6.0 %)".to_string(),
            })),
            elapsed_ms: 12.0,
        },
        FromWorker::SolveResult {
            job_id: 8,
            response: Box::new(SolveResponse::AnalysisFailed {
                message: "no anchor".to_string(),
                missing_anchor: true,
            }),
            elapsed_ms: 1.0,
        },
    ] {
        round_trip_from(&message);
    }
}

#[test]
fn the_metrics_and_tilt_messages_round_trip() {
    let spec = SceneSpec {
        planes: planes_to_data(&StandardGemCuts::standard_round_brilliant()),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: 0.6,
            pitch: 0.45,
            distance: 2.4,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.85,
            0.95,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 12,
        width: 64,
        height: 48,
        hdr_id: None,
    };
    let lit_by_map = SceneSpec {
        hdr_id: Some(3),
        ..spec.clone()
    };
    for message in [
        ToWorker::Solve {
            job_id: 9,
            design_toml: String::new(),
            request: SolveRequest::Metrics {
                params: MetricsParams::from_scene(&spec),
            },
        },
        ToWorker::Solve {
            job_id: 9,
            design_toml: String::new(),
            request: SolveRequest::Metrics {
                params: MetricsParams::from_scene(&lit_by_map),
            },
        },
        ToWorker::Solve {
            job_id: 10,
            design_toml: String::new(),
            request: SolveRequest::Tilt {
                params: TiltParams::from_scene(&spec),
            },
        },
    ] {
        round_trip_to(&message);
    }
    let axis = |azimuth_deg: f32| TiltAxisData {
        azimuth_deg,
        brilliance: vec![1.0; 181],
        extinction: vec![2.5; 181],
        windowing: vec![-0.0; 181],
        extras: None,
    };
    for scored_under in [ScoredUnder::Preset(5), ScoredUnder::HdrMap(3)] {
        round_trip_from(&FromWorker::SolveResult {
            job_id: 9,
            response: Box::new(SolveResponse::Metrics(MetricsResultData {
                brilliance_pct: 61.25,
                fire_index: 1.5,
                scintillation_pct: 40.0,
                windowing_pct: 8.75,
                extinction_pct: 14.0,
                scored_under,
                doubling_arcmin: 3.5,
                aset: Some(
                    pleochroma::color::metrics::AsetAreaShares {
                        red_pct: 44.0,
                        green_pct: 19.0,
                        blue_pct: 16.0,
                        leak_pct: 8.75,
                        lost_pct: 12.0,
                        contrast: 27.5,
                    }
                    .into(),
                ),
                measurement: MeasurementData::Measured,
                ..bare_metrics(scored_under)
            })),
            elapsed_ms: 40.0,
        });
    }
    round_trip_from(&FromWorker::SolveResult {
        job_id: 10,
        response: Box::new(SolveResponse::TiltCurves(TiltResultData {
            axes: vec![axis(0.0), axis(45.0), axis(90.0), axis(135.0)],
            tilt_to_window_state: TiltToWindowStateData::Crossed,
            tilt_to_window_deg: Some(37.5),
        })),
        elapsed_ms: 3000.0,
    });
}

/// A result of an unmeasured view under `scored_under`, every appended field absent.
fn bare_metrics(scored_under: ScoredUnder) -> MetricsResultData {
    MetricsResultData {
        brilliance_pct: 1.0,
        fire_index: 2.0,
        scintillation_pct: 0.5,
        windowing_pct: 0.0,
        extinction_pct: 4.0,
        scored_under,
        doubling_arcmin: 2.5,
        aset: None,
        measurement: MeasurementData::Unavailable(ObservationReason::MissingReference),
        fire_measured: false,
        scintillation_measured: false,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        head_deg: None,
        table_up: false,
    }
}

/// The request's and the result's layout, pinned.
///
/// The request ends with `finishes`, `hdr_yaw` (four bytes) and `head_shadow_deg` (four
/// bytes); `hdr_id` is before `finishes`. The result is the five figures, `scored_under`,
/// `doubling_arcmin`, the Zones shares and then the appended fields.
#[test]
fn the_metrics_hdr_fields_are_pinned() {
    let spec = |hdr_id| SceneSpec {
        planes: Vec::new(),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: 0.6,
            pitch: 0.45,
            distance: 2.4,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.85,
            0.95,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 12,
        width: 64,
        height: 48,
        hdr_id,
    };
    let request = |hdr_id| {
        let mut bytes = encode_to_worker(&ToWorker::Solve {
            job_id: 9,
            design_toml: String::new(),
            request: SolveRequest::Metrics {
                params: MetricsParams::from_scene(&spec(hdr_id)),
            },
        })
        .expect("encodes");
        // The head shadow of 16.0 (`00 00 80 41`) ends the request; before it an unturned
        // map's `hdr_yaw` is four zero bytes.
        assert_eq!(bytes.split_off(bytes.len() - 4), [0x00, 0x00, 0x80, 0x41]);
        assert_eq!(bytes.split_off(bytes.len() - 4), [0x00; 4]);
        bytes
    };
    // `Option<u64>`: a tag byte, then the varint (300 = AC 02); then the `FinishSpec`
    // (`AllPolished` = variant 0, one byte).
    let named = request(Some(300));
    assert_eq!(named[named.len() - 4..], [0x01, 0xAC, 0x02, 0x00]);
    let unnamed = request(None);
    assert_eq!(unnamed[unnamed.len() - 2..], [0x00, 0x00]);

    // `FrostedGirdle` = variant 1; `PerFacet` = variant 2, a varint length, one byte per bool.
    let finished = |finishes| {
        let mut scene = spec(None);
        scene.finishes = finishes;
        let mut bytes = encode_to_worker(&ToWorker::Solve {
            job_id: 9,
            design_toml: String::new(),
            request: SolveRequest::Metrics {
                params: MetricsParams::from_scene(&scene),
            },
        })
        .expect("encodes");
        bytes.truncate(bytes.len() - 8);
        bytes[bytes.len() - 6..].to_vec()
    };
    assert_eq!(
        finished(FinishSpec::FrostedGirdle)[4..],
        [0x00, 0x01],
        "no map, then the frosted girdle"
    );
    assert_eq!(
        finished(FinishSpec::PerFacet(vec![true, false, true])),
        [0x00, 0x02, 0x03, 0x01, 0x00, 0x01],
        "no map, then PerFacet of three"
    );

    // A map that follows the camera carries the camera's yaw as its `hdr_yaw`: 0.6 is
    // `9A 99 19 3F`, the four bytes before the head shadow.
    let mut following = spec(None);
    following.lighting = following.lighting.with_hdr_turn(0.0, true);
    let bytes = encode_to_worker(&ToWorker::Solve {
        job_id: 9,
        design_toml: String::new(),
        request: SolveRequest::Metrics {
            params: MetricsParams::from_scene(&following),
        },
    })
    .expect("encodes");
    assert_eq!(
        bytes[bytes.len() - 8..],
        [0x9A, 0x99, 0x19, 0x3F, 0x00, 0x00, 0x80, 0x41]
    );

    // SolveResult = variant 8, job 9; Metrics = response variant 6; five f32s; then
    // `ScoredUnder`: HdrMap = variant 1 with id 300 (AC 02), Preset = variant 0 with the
    // zigzag varint of -1 (01); then the f32 Doubling figure (2.5 = `00 00 20 40`), the absent
    // Zones shares (`Option` tag `00`), the measurement (`Unavailable` = variant 2 with
    // `MissingReference` = reason 10, `0A`), the two flags `00 00`, the four absent groups
    // `00 00 00 00`, the absent head `00`, `table_up` `00` and the f64 elapsed time.
    let result = |scored_under| {
        hex(&encode_from_worker(&FromWorker::SolveResult {
            job_id: 9,
            response: Box::new(SolveResponse::Metrics(bare_metrics(scored_under))),
            elapsed_ms: 0.0,
        })
        .expect("encodes"))
    };
    let body = "06 00 00 80 3F 00 00 00 40 00 00 00 3F 00 00 00 00 00 00 80 40";
    let tail = "00 00 20 40 00 02 0A 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
    assert_eq!(
        result(ScoredUnder::HdrMap(300)),
        format!("08 09 {body} 01 AC 02 {tail}")
    );
    assert_eq!(
        result(ScoredUnder::Preset(-1)),
        format!("08 09 {body} 00 01 {tail}")
    );
}

#[test]
fn garbage_is_an_error_not_a_panic() {
    assert!(decode_to_worker(&[0xff, 0xff, 0xff]).is_err());
    assert!(decode_from_worker(&[]).is_err());
}

/// The band fields pinned: `body_color_bands` is a varint length and then each row as three
/// little-endian `f32`s, `absorption_path_scale_override` a 0/1 tag before its payload.
/// `DesignMaterialOverrides` is `refractive_index_override` (`None` = 00), `body_color_override`
/// (`None` = 00), then the two band fields, the optional pattern tag and the optional
/// color-variant tag.
#[test]
fn the_band_fields_wire_format_is_pinned_and_round_trips() {
    let overrides = crate::scene::DesignMaterialOverrides {
        body_color_bands: vec![[1.0, 2.0, 3.0]],
        absorption_path_scale_override: Some(2.0),
        color_pattern_override: None,
        ..crate::scene::DesignMaterialOverrides::default()
    };
    let bytes = postcard::to_allocvec(&overrides).expect("encodes");
    assert_eq!(
        hex(&bytes),
        "00 00 01 00 00 80 3F 00 00 00 40 00 00 40 40 01 00 00 00 40 00 00"
    );
    let back: crate::scene::DesignMaterialOverrides =
        postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(back, overrides);
    assert_eq!(
        hex(
            &postcard::to_allocvec(&crate::scene::DesignMaterialOverrides::default())
                .expect("encodes")
        ),
        "00 00 00 00 00 00"
    );

    // The retarget target carries the same two fields after its four older ones.
    let target = MaterialSelectionData {
        body_color_bands: vec![[460.0, 45.0, 0.25]],
        absorption_path_scale_override: Some(1.5),
        color_pattern_override: None,
        ..MaterialSelectionData::default()
    };
    let bytes = postcard::to_allocvec(&target).expect("encodes");
    let back: MaterialSelectionData = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(back, target);
    let selection = pleochroma_cut_core::MaterialSelection::from(back);
    assert_eq!(
        selection.body_color_bands_override,
        Some(vec![[460.0, 45.0, 0.25]])
    );
    assert_eq!(selection.absorption_path_scale_override, Some(1.5));
    assert_eq!(MaterialSelectionData::from(&selection), target);
}

/// A color variant snapshot of the given rank for the wire tests: a uniaxial one (two band
/// sets, no beta set) or a biaxial one (three), one energy band and one wavelength band so
/// both band shapes cross.
fn wire_variant(biaxial: bool) -> pleochroma_cut_core::material::VariantChoice {
    use pleochroma::optics::absorption::{AbsorptionBand, AbsorptionTensor};
    let absorption = if biaxial {
        AbsorptionTensor::biaxial(
            vec![AbsorptionBand::new(640.0, 44.4, 0.31)],
            vec![AbsorptionBand::energy(550.0, 1500.5, 0.35)],
            vec![AbsorptionBand::new(460.0, 39.9, 0.55)],
        )
    } else {
        AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(550.0, 1500.5, 0.35)],
            vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
        )
    };
    pleochroma_cut_core::material::VariantChoice {
        key: if biaxial {
            "alexandrite.test"
        } else {
            "sapphire.test"
        }
        .to_owned(),
        label: "Test Variant".to_owned(),
        absorption,
        unit: pleochroma::optics::materials::AbsorptionUnit::PerMm,
        reference_path_mm: 6.0,
    }
}

/// The color variant crosses both positional records bit for bit (a uniaxial and a biaxial
/// snapshot), after the pattern tag, and reaches the selection a Worker rebuilds.
#[test]
fn the_color_variant_wire_format_round_trips_for_both_records() {
    for biaxial in [false, true] {
        let variant = wire_variant(biaxial);
        let overrides = crate::scene::DesignMaterialOverrides {
            color_variant: Some(variant.clone()),
            ..crate::scene::DesignMaterialOverrides::default()
        };
        let bytes = postcard::to_allocvec(&overrides).expect("encodes");
        // Five unset fields, then the Some tag of the appended variant.
        assert_eq!(&bytes[..6], &[0, 0, 0, 0, 0, 1]);
        let back: crate::scene::DesignMaterialOverrides =
            postcard::from_bytes(&bytes).expect("decodes");
        assert_eq!(back, overrides);
        assert_eq!(back.color_variant.as_ref(), Some(&variant));

        let target = MaterialSelectionData {
            color_variant: Some(variant.clone()),
            ..MaterialSelectionData::default()
        };
        let bytes = postcard::to_allocvec(&target).expect("encodes");
        let back: MaterialSelectionData = postcard::from_bytes(&bytes).expect("decodes");
        assert_eq!(back, target);
        let selection = pleochroma_cut_core::MaterialSelection::from(back);
        assert_eq!(selection.color_variant_override.as_ref(), Some(&variant));
        assert_eq!(MaterialSelectionData::from(&selection), target);
        assert_eq!(
            crate::scene::DesignMaterialOverrides::from_selection(&selection),
            overrides
        );
    }
}

/// A JSON record without the `color_variant` key still reads, with no variant: the serde
/// default every self-describing reader of these records relies on.
#[test]
fn a_protocol_30_shaped_record_reads_without_a_variant() {
    let overrides = r#"{"refractive_index_override":null,"body_color_override":[0.2,0.4,0.6],
        "body_color_bands":[],"absorption_path_scale_override":null,"color_pattern_override":null}"#;
    let old: crate::scene::DesignMaterialOverrides =
        serde_json::from_str(overrides).expect("old overrides JSON");
    assert_eq!(old.color_variant, None);
    assert_eq!(old.body_color_override, Some([0.2, 0.4, 0.6]));
    let selection = r#"{"name":"Quartz","specific_gravity_override":null,
        "refractive_index_override":null,"body_color_override":null}"#;
    let old: MaterialSelectionData = serde_json::from_str(selection).expect("old selection JSON");
    assert_eq!(old.color_variant, None);
    assert_eq!(old.name.as_deref(), Some("Quartz"));
}

/// The body-color job crosses the page/Worker boundary both ways.
#[test]
fn the_body_colour_job_round_trips() {
    use crate::solve::{BodyColorParams, BodyColorResultData};
    let request = ToWorker::Solve {
        job_id: 9,
        design_toml: String::new(),
        request: SolveRequest::BodyColor {
            params: BodyColorParams {
                lch: [50.0, 30.0, 265.0],
                path_mm: 5.0,
            },
        },
    };
    round_trip_to(&request);

    let answer = FromWorker::SolveResult {
        job_id: 9,
        response: Box::new(SolveResponse::BodyColor(BodyColorResultData {
            lch: [50.0, 30.0, 265.0],
            path_mm: 5.0,
            delta_e: 0.5,
            reachable: true,
            bands: vec![[460.0, 45.0, 0.25]],
            triple: [0.1, 0.2, 0.3],
            swatches: vec![[0.2, 0.3, 0.9]],
        })),
        elapsed_ms: 150.0,
    };
    round_trip_from(&answer);
}

/// The Color Pattern editor's color solve crosses the page/Worker boundary both ways. The
/// Worker's handler answers with the pattern solved (an already solved pattern needs no solver
/// work); a cancelled job answers `Cancelled`; a pattern the renderer would refuse is rejected
/// when decoded.
#[test]
fn a_pattern_colors_job_round_trips() {
    use pleochroma_cut_core::material::pattern::{
        PATTERN_FORMAT_VERSION, PatternAxis, TemplateId, template,
    };
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[500.0, 40.0, 0.2]]));
    }
    let request = ToWorker::Solve {
        job_id: 11,
        design_toml: String::new(),
        request: SolveRequest::PatternColors {
            pattern: pattern.clone(),
            path_mm: 9.905,
        },
    };
    round_trip_to(&request);
    let answer = FromWorker::SolveResult {
        job_id: 11,
        response: Box::new(SolveResponse::PatternColors(Some(pattern.clone()))),
        elapsed_ms: 12.0,
    };
    round_trip_from(&answer);
    let ToWorker::Solve { request, .. } = &request else {
        panic!("a solve message");
    };
    assert_eq!(
        crate::solve::handle_solve("", request),
        SolveResponse::PatternColors(Some(pattern.clone())),
        "the handler needs only the pattern and the path"
    );
    let cancel = std::sync::atomic::AtomicBool::new(true);
    assert_eq!(
        crate::solve::handle_solve_with("", request, &crate::solve::SolveHooks::quiet(&cancel)),
        SolveResponse::Cancelled
    );

    // A pattern a Worker cannot use is refused when the request is decoded.
    let mut broken = pattern;
    broken.version = PATTERN_FORMAT_VERSION + 1;
    let bytes = postcard::to_allocvec(&SolveRequest::PatternColors {
        pattern: broken,
        path_mm: 9.905,
    })
    .expect("encodes");
    assert!(postcard::from_bytes::<SolveRequest>(&bytes).is_err());
}

/// `SetEffects` is `ToWorker` variant 13. The default record is pinned:
/// four "none" bytes (inclusions, second axis, structure, the empty facet list), the default
/// machine (arm offset 0, lap 100 mm, mast 0, sweep 40 to 80 mm: five `f32`) and the unset edge
/// (three `f32`). A busy record round-trips.
#[test]
fn set_effects_is_pinned_and_round_trips() {
    use crate::scene::{EdgeSpec, EffectsSpec};

    let default = ToWorker::SetEffects {
        scene_id: 5,
        effects: EffectsSpec::default(),
    };
    assert_eq!(
        hex(&encode_to_worker(&default).expect("encodes")),
        "0D 05 00 00 00 00 00 00 00 00 00 00 C8 42 00 00 00 00 00 00 20 42 00 00 A0 42 \
         00 00 00 00 00 00 00 00 00 00 00 00"
    );
    round_trip_to(&default);

    let busy = ToWorker::SetEffects {
        scene_id: 6,
        effects: EffectsSpec {
            facet_surfaces: vec![0, 0x0000_1002],
            edge: EdgeSpec {
                width: 0.02,
                alpha: 0.3,
                halo_rq_nm: 8.0,
            },
            ..EffectsSpec::default()
        },
    };
    round_trip_to(&busy);
}
