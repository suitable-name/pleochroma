use super::*;
use crate::bridge::render_thread::RenderContext;
use pleochroma::{
    optics::raytracer::LightingPreset, renderer::optical_overlay::OpticalPresentation,
};
use std::sync::Mutex;

fn picture(width: u32, height: u32, rgba: &mut [u8]) -> Picture<'_> {
    Picture {
        width,
        height,
        color_space: ColorSpace::Srgb,
        rgba,
    }
}

fn default_scene() -> SceneSnapshot {
    SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap()
}

#[test]
fn clean_export_returns_before_diagnostic_validation_or_allocation() {
    let scene = default_scene();
    let mut bytes = [11, 22, 33, 44];
    let cancel = AtomicBool::new(true);
    let mut reports = 0;
    assert_eq!(
        apply(
            &scene,
            [0.0, 0.0],
            picture(u32::MAX, u32::MAX, &mut bytes),
            &cancel,
            &mut |_| reports += 1
        )
        .unwrap(),
        None
    );
    assert_eq!(bytes, [11, 22, 33, 44]);
    assert_eq!(reports, 0);
}

#[test]
fn diagnostic_export_has_explicit_quality_metadata_and_preserves_transparency() {
    let mut scene = default_scene();
    scene.optical_diagnostics = Some(OpticalPresentation {
        layers: [true; 4],
        ..OpticalPresentation::default()
    });
    let mut bytes = vec![0; 16 * 16 * 4];
    let cancel = AtomicBool::new(false);
    let text = apply(
        &scene,
        [scene.yaw, scene.pitch],
        picture(16, 16, &mut bytes),
        &cancel,
        &mut |_| {},
    )
    .unwrap()
    .unwrap();
    assert!(text.contains("4 deterministic samples/pixel"));
    assert!(text.contains("dispersion potential"));
    assert!(bytes.iter().all(|b| *b == 0));
    scene.lighting_preset = LightingPreset::Aset;
    assert_eq!(
        apply(
            &scene,
            [0.0, 0.0],
            picture(16, 16, &mut bytes),
            &cancel,
            &mut |_| {},
        ),
        Err(DiagnosticError::Refused(
            "Optical Diagnostics cannot be combined with ASET"
        ))
    );
}

/// Each reason a picture gets no diagnostics has its own variant.
#[test]
fn the_pass_says_whether_it_was_refused_cancelled_or_failed() {
    let mut scene = default_scene();
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    let run = |scene: &SceneSnapshot, width: u32, len: usize, cancelled: bool| {
        let mut bytes = vec![0; len];
        apply(
            scene,
            [scene.yaw, scene.pitch],
            picture(width, 16, &mut bytes),
            &AtomicBool::new(cancelled),
            &mut |_| {},
        )
    };
    let full = 16 * 16 * 4;
    let dimensions = Err(DiagnosticError::Failed(
        "Invalid diagnostic export dimensions".to_owned(),
    ));
    assert_eq!(
        run(&scene, 16, full, true),
        Err(DiagnosticError::Cancelled)
    );
    assert_eq!(run(&scene, 16, full - 4, false), dimensions);
    assert_eq!(run(&scene, 0, full, false), dimensions);

    let mut bytes = vec![0; full];
    let no_tile = apply_planned(
        &scene,
        [scene.yaw, scene.pitch],
        picture(16, 16, &mut bytes),
        &AtomicBool::new(false),
        &mut |_| {},
        Plan {
            tile_rows: 0,
            workers: 1,
        },
    );
    assert_eq!(
        no_tile,
        Err(DiagnosticError::Failed(
            "Diagnostic export exceeds tile memory budget".to_owned()
        ))
    );

    scene.distance = f32::NAN;
    let camera = run(&scene, 16, full, false);
    assert!(
        matches!(
            &camera,
            Err(DiagnosticError::Failed(text))
                if text.starts_with("Diagnostic export: the camera is not valid: ")
        ),
        "{camera:?}"
    );

    scene.optical_diagnostics = None;
    assert_eq!(run(&scene, 16, full, true), Ok(None));
}

/// A failed tile is the answer even beside cancelled ones, and a cancel stops no other tile.
#[test]
fn a_failure_wins_over_a_cancel_and_a_cancel_over_nothing() {
    use DiagnosticError::{Cancelled, Failed};
    let run = |answers: [Result<(), DiagnosticError>; 3]| {
        let mut bytes = [0_u8; 12];
        let tiles: Vec<(usize, &mut [u8])> = bytes.chunks_mut(4).enumerate().collect();
        let asked = Mutex::new(Vec::new());
        let render = |y: usize, _: &mut [u8]| {
            asked.lock().unwrap().push(y);
            answers[y].clone()
        };
        let outcome = trace_tiles(tiles, 1, &render, &mut |_| {});
        (outcome, asked.into_inner().unwrap())
    };
    let x = || Err(Failed("x".to_owned()));

    let (outcome, asked) = run([Err(Cancelled), x(), Ok(())]);
    assert_eq!(outcome, x());
    assert_eq!(asked, [0, 1]);

    let (outcome, asked) = run([Err(Cancelled), Err(Cancelled), Err(Cancelled)]);
    assert_eq!(outcome, Err(Cancelled));
    assert_eq!(asked, [0, 1, 2]);

    let (outcome, _) = run([Ok(()), Err(Cancelled), Ok(())]);
    assert_eq!(outcome, Err(Cancelled));

    let (outcome, asked) = run([x(), Err(Failed("y".to_owned())), Err(Cancelled)]);
    assert_eq!(outcome, x());
    assert_eq!(asked, [0]);

    let (outcome, _) = run([Ok(()), Ok(()), Ok(())]);
    assert_eq!(outcome, Ok(()));
}

/// The tiles are traced on several threads and in different heights; the picture must
/// not depend on either, and the overlay must land on opaque pixels.
#[test]
fn parallel_tiles_match_the_sequential_reference_and_report_progress() {
    let mut scene = default_scene();
    scene.optical_diagnostics = Some(OpticalPresentation {
        layers: [true; 4],
        opacity: 1.0,
        ..OpticalPresentation::default()
    });
    let pose = [scene.yaw, scene.pitch];
    let cancel = AtomicBool::new(false);
    let (width, height) = (64_u32, 40_u32);
    let run = |plan: Plan, fractions: &mut Vec<f32>| {
        let mut bytes = vec![255; 64 * 40 * 4];
        apply_planned(
            &scene,
            pose,
            picture(width, height, &mut bytes),
            &cancel,
            &mut |fraction| fractions.push(fraction),
            plan,
        )
        .unwrap();
        bytes
    };
    let mut sequential_progress = Vec::new();
    let sequential = run(
        Plan {
            tile_rows: 64,
            workers: 1,
        },
        &mut sequential_progress,
    );
    let mut parallel_progress = Vec::new();
    let parallel = run(
        Plan {
            tile_rows: 7,
            workers: 4,
        },
        &mut parallel_progress,
    );
    assert!(
        sequential != vec![255; 64 * 40 * 4],
        "the overlay must change opaque beauty pixels"
    );
    assert_eq!(sequential, parallel);
    assert_eq!(sequential_progress, vec![1.0]);
    assert_eq!(parallel_progress.len(), 6, "ceil(40 / 7) tiles");
    assert!(parallel_progress.windows(2).all(|pair| pair[0] < pair[1]));
    assert!((parallel_progress[5] - 1.0).abs() < f32::EPSILON);
}

/// An export whose helpers the system refuses is complete and the same.
#[test]
fn refused_helpers_change_no_pixel_of_a_diagnostic_export() {
    let mut scene = default_scene();
    scene.optical_diagnostics = Some(OpticalPresentation {
        layers: [true; 4],
        opacity: 1.0,
        ..OpticalPresentation::default()
    });
    let pose = [scene.yaw, scene.pitch];
    let cancel = AtomicBool::new(false);
    let run = |fractions: &mut Vec<f32>| {
        let mut bytes = vec![255; 64 * 40 * 4];
        apply_planned(
            &scene,
            pose,
            picture(64, 40, &mut bytes),
            &cancel,
            &mut |fraction| fractions.push(fraction),
            Plan {
                tile_rows: 7,
                workers: 4,
            },
        )
        .unwrap();
        bytes
    };
    let usual = run(&mut Vec::new());
    let fault = crate::harness_support::refuse_next_thread("optical-tiles");
    let mut reports = Vec::new();
    let alone = run(&mut reports);
    assert!(fault.reached());
    assert_eq!(usual, alone);
    let sixths: Vec<f32> = (1..=6_u8).map(|n| f32::from(n) / 6.0).collect();
    assert_eq!(reports, sixths);
}

/// The first failure is the answer, later tiles are skipped, a panic is a sentence.
#[test]
fn a_failing_tile_stops_the_others_and_ends_the_report() {
    let run = |count: usize, script: fn(usize) -> Result<(), DiagnosticError>| {
        let mut bytes = vec![0_u8; count * 4];
        let tiles: Vec<(usize, &mut [u8])> = bytes.chunks_mut(4).enumerate().collect();
        let asked = Mutex::new(Vec::new());
        let render = |y: usize, _: &mut [u8]| {
            asked.lock().unwrap().push(y);
            script(y)
        };
        let mut reports = Vec::new();
        let outcome = trace_tiles(tiles, 1, &render, &mut |done| reports.push(done));
        (outcome, asked.into_inner().unwrap(), reports)
    };

    let (outcome, _, reports) = run(4, |_| Ok(()));
    assert_eq!(outcome, Ok(()));
    assert_eq!(reports, [0.25, 0.5, 0.75, 1.0]);

    let (outcome, asked, reports) = run(4, |y| {
        if y == 1 {
            Err(DiagnosticError::Failed("x".to_owned()))
        } else {
            Ok(())
        }
    });
    assert_eq!(outcome, Err(DiagnosticError::Failed("x".to_owned())));
    assert_eq!(asked, [0, 1]);
    assert_eq!(reports, [0.25]);

    let (outcome, _, _) = run(4, |y| {
        assert_ne!(y, 1, "boom");
        Ok(())
    });
    let Err(DiagnosticError::Failed(text)) = outcome else {
        panic!("a panic is a failure");
    };
    assert!(
        text.starts_with("Diagnostic export: the analysis stopped because of an internal error (")
            && text.contains("boom"),
        "{text}"
    );

    let (outcome, asked, reports) = run(0, |_| Ok(()));
    assert_eq!(outcome, Ok(()));
    assert_eq!(asked, [] as [usize; 0]);
    assert_eq!(reports, [] as [f32; 0]);
}

/// The scintillation layer is read pixel by pixel, so the picture does not depend on the
/// tile height or the thread count with it either.
#[test]
fn scintillation_tiles_match_the_sequential_reference() {
    let mut scene = default_scene();
    let style = OpticalPresentation {
        layers: [true, false, false, false],
        opacity: 1.0,
        scintillation: true,
        ..OpticalPresentation::default()
    };
    scene.optical_diagnostics = Some(style);
    let pose = [scene.yaw, scene.pitch];
    let cancel = AtomicBool::new(false);
    let (width, height) = (64_u32, 40_u32);
    let run = |scene: &SceneSnapshot, plan: Plan| {
        let mut bytes = vec![255; 64 * 40 * 4];
        apply_planned(
            scene,
            pose,
            picture(width, height, &mut bytes),
            &cancel,
            &mut |_| {},
            plan,
        )
        .unwrap();
        bytes
    };
    let sequential = run(
        &scene,
        Plan {
            tile_rows: 64,
            workers: 1,
        },
    );
    let tiled = run(
        &scene,
        Plan {
            tile_rows: 7,
            workers: 4,
        },
    );
    assert_eq!(sequential, tiled);
    scene.optical_diagnostics = Some(OpticalPresentation {
        scintillation: false,
        ..style
    });
    let without = run(
        &scene,
        Plan {
            tile_rows: 64,
            workers: 1,
        },
    );
    assert_ne!(
        sequential, without,
        "the white-violet diamonds must be drawn"
    );
}

/// The pass traces the scene's finishes: a frosted stone gives another picture, and the
/// legend stops listing frosting as unreproduced (a polished legend is unchanged).
#[test]
fn the_export_traces_the_frosted_facets_and_the_legend_says_so() {
    let mut scene = default_scene();
    scene.optical_diagnostics = Some(OpticalPresentation {
        layers: [true; 4],
        opacity: 1.0,
        ..OpticalPresentation::default()
    });
    let pose = [scene.yaw, scene.pitch];
    let cancel = AtomicBool::new(false);
    let run = |scene: &SceneSnapshot| {
        let mut bytes = vec![255; 32 * 32 * 4];
        let text = apply(
            scene,
            pose,
            picture(32, 32, &mut bytes),
            &cancel,
            &mut |_| {},
        )
        .unwrap()
        .unwrap();
        (bytes, text)
    };
    assert!(
        scene.facet_finishes.is_empty(),
        "test premise: a polished scene"
    );
    let (polished, polished_text) = run(&scene);
    assert!(
        polished_text.contains("scattering, frosting and edge rounding are not reproduced.")
    );
    let (again, _) = run(&scene);
    assert_eq!(polished, again, "the pass is repeatable");

    scene.facet_finishes = vec![FacetFinish::Frosted; scene.active_planes.len()];
    let (frosted, frosted_text) = run(&scene);
    assert_ne!(polished, frosted, "frosted facets change the light paths");
    let (frosted_again, _) = run(&scene);
    assert_eq!(frosted, frosted_again, "a frosted pass is repeatable");
    assert!(!frosted_text.contains("frosting,"), "{frosted_text}");
    assert!(
        frosted_text.contains("Frosted facets and the frosted girdle"),
        "{frosted_text}"
    );
    assert!(frosted_text.contains("scattering and edge rounding are not reproduced."));
}

#[test]
fn scintillation_alone_is_a_valid_layer_choice_and_the_legend_names_it() {
    let mut scene = default_scene();
    scene.optical_diagnostics = Some(OpticalPresentation {
        layers: [false; 4],
        scintillation: true,
        ..OpticalPresentation::default()
    });
    assert_eq!(refusal(&scene), None);
    let with = sweep_legend(&scene, 8, 8, "Sweep").unwrap();
    assert!(
        with.contains(
            "Scintillation (white-violet diamonds): how much each spot changes over a rock of +/-3 degrees in two directions, fixed scale 0-100.\n"
        ),
        "{with}"
    );
    assert!(
        with.contains(
            "Analytical light paths; Fire = dispersion potential, color spread of 420 to 620 nm on a fixed scale from 0.38 to 1.22 degrees.\n"
        ),
        "{with}"
    );
    assert!(!with.contains("HUD"), "{with}");
    // Without the layer the legend has no scintillation line.
    scene.optical_diagnostics = Some(OpticalPresentation {
        layers: [false; 4],
        map_mode: true,
        ..OpticalPresentation::default()
    });
    let without = sweep_legend(&scene, 8, 8, "Sweep").unwrap();
    assert!(!without.contains("Scintillation"), "{without}");
    assert!(
        without.ends_with("Light left untraced is Unresolved.\nSweep\n"),
        "{without}"
    );
}

/// The legend of a made-up overlay, as the desktop writes it, states model 2. Fails when it
/// names another stop rule, hides an earlier stop or Unresolved, keeps one of the statements
/// of the earlier model, or the frost words go.
#[test]
fn the_legend_states_model_two() {
    let mut scene = default_scene();
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    let polished = sweep_legend(&scene, 8, 8, "Sweep").unwrap();
    assert!(
        polished.contains(
            "scattering, frosting and edge rounding are not reproduced.\n\
             Branches below one thousandth stop. Limits or an unsolved crossing can stop a \
             path earlier. Light left untraced is Unresolved.\nSweep\n"
        ),
        "{polished}"
    );
    for gone in [
        concat!("ten-", "bounce"),
        concat!("hit rays, ", "not radiance"),
        "Bounce-budget",
        "polarization",
        "birefringence",
        "surface glare",
    ] {
        assert!(!polished.contains(gone), "{gone:?} in {polished}");
    }
    scene.facet_finishes = vec![FacetFinish::Frosted; scene.active_planes.len()];
    let frosted = sweep_legend(&scene, 8, 8, "Sweep").unwrap();
    assert!(
        frosted.contains(
            "scattering and edge rounding are not reproduced. Frosted facets and the \
             frosted girdle are traced as drawn; Ground surface grades are not.\n\
             Branches below one thousandth stop."
        ),
        "{frosted}"
    );
}

#[test]
fn refusals_name_aset_empty_stones_and_empty_layer_choices() {
    let mut scene = default_scene();
    assert_eq!(refusal(&scene), None, "no opt-in, nothing to refuse");
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    assert_eq!(refusal(&scene), None);
    let style = scene.optical_diagnostics.as_mut().unwrap();
    style.layers = [false; 4];
    assert!(refusal(&scene).unwrap().contains("layer"));
    scene.optical_diagnostics.as_mut().unwrap().map_mode = true;
    assert_eq!(refusal(&scene), None, "the map alone is a valid choice");
    scene.lighting_preset = LightingPreset::Aset;
    assert!(refusal(&scene).unwrap().contains("ASET"));
    scene.optical_diagnostics = None;
    assert_eq!(refusal(&scene), None);
}

/// Fails when a still without room for its legend is only refused after its render.
#[test]
fn a_still_too_small_for_its_legend_is_refused_by_size() {
    let mut scene = default_scene();
    assert_eq!(still_refusal(&scene, [8, 8]), None, "no opt-in, no legend");
    let style = OpticalPresentation::default();
    scene.optical_diagnostics = Some(style);
    let [width, height] =
        pleochroma_editor::optical_view::legend::legend_minimum_size([200, 200], style)
            .expect("the font opens");
    assert_eq!(still_refusal(&scene, [width, height]), None);
    for size in [[width - 1, height], [width, height - 1]] {
        let refused = still_refusal(&scene, size).expect("the legend does not fit");
        assert!(refused.contains(&format!("{width} x {height}")), "{refused}");
    }
    assert_eq!(refusal(&scene), None, "a video frame carries no legend");
    scene.stone_pose.tilt_deg = 30.0;
    let refused = still_refusal(&scene, [8, 8]).expect("the pose is refused");
    assert!(refused.contains("Stone Pose"), "the scene is named first: {refused}");
}

#[test]
fn a_stone_pose_refuses_an_export_with_diagnostics_only() {
    let mut scene = default_scene();
    scene.stone_pose.tilt_deg = 30.0;
    assert_eq!(refusal(&scene), None, "no opt-in, nothing to refuse");
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    assert!(refusal(&scene).unwrap().contains("Stone Pose"));
    scene.clear_stone_pose();
    assert_eq!(refusal(&scene), None);
}

/// A change of the scene and its name.
type SceneChange = (&'static str, fn(&mut SceneSnapshot));

/// The legend describes the frames and is no key of them.
#[test]
fn the_legend_does_not_tell_two_stones_apart() {
    let mut scene = default_scene();
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    let base = sweep_legend(&scene, 8, 8, "Sweep").unwrap();
    let changes: [SceneChange; 5] = [
        ("stone", |scene| {
            scene.active_planes = pleochroma::geometry::cuts::StandardGemCuts::emerald_cut();
        }),
        ("light", |scene| scene.light_yaw += 0.4),
        ("roll", |scene| scene.camera_roll = 0.3),
        ("pan", |scene| scene.camera_pan = [0.1, 0.0]),
        ("exposure", |scene| scene.exposure *= 2.0),
    ];
    for (name, change) in changes {
        let mut other = scene.clone();
        change(&mut other);
        assert_eq!(
            sweep_legend(&other, 8, 8, "Sweep").unwrap(),
            base,
            "{name}"
        );
    }
}

#[test]
fn the_video_legend_has_no_pose_and_changes_with_every_setting() {
    let mut scene = default_scene();
    assert_eq!(sweep_legend(&scene, 8, 8, "Sweep"), None);
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    let base = sweep_legend(&scene, 8, 8, "Sweep axis 0").unwrap();
    assert!(base.contains("Pose varies per frame"));
    assert!(base.ends_with("Sweep axis 0\n"));
    for changed in [
        OpticalPresentation {
            opacity: 0.8,
            ..OpticalPresentation::default()
        },
        OpticalPresentation {
            layers: [true, true, false, false],
            ..OpticalPresentation::default()
        },
        OpticalPresentation {
            map_mode: true,
            ..OpticalPresentation::default()
        },
        OpticalPresentation {
            high_contrast: true,
            ..OpticalPresentation::default()
        },
    ] {
        scene.optical_diagnostics = Some(changed);
        assert_ne!(sweep_legend(&scene, 8, 8, "Sweep axis 0").unwrap(), base);
    }
}
