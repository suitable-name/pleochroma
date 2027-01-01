use super::{
    AxesStep, SweepState, Swept, axes_step,
    bench::{GUARD, axes, key, key_of, land, landing, launches, measurable, recording},
    end_of_skip,
    ledger::{SweepLedger, Wanted},
    request_axes_for_stone, swept, tilt_sweep_material,
};

/// The tilt sweep traces the material the render builds for a sized stone
/// (`apply_material_overrides` with only the stone size dialled in); an unsized stone gets the
/// face-up calibration scale only.
#[test]
fn the_tilt_sweep_material_is_the_sized_render_material() {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        render_setup::{MaterialOverrides, apply_material_overrides, measure_model_width},
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let width = measure_model_width(&planes);
    let override_banded = GemMaterial::sapphire().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0);
    for (name, material_override) in [("Emerald", None), ("Sapphire", Some(&override_banded))] {
        let bare = material_override
            .cloned()
            .or_else(|| GemMaterial::by_name(name))
            .expect("resolves");
        for stone_width_mm in [0.0_f32, 10.87] {
            let got = tilt_sweep_material(&[], material_override, name, stone_width_mm, &planes)
                .expect("resolves");
            let render = apply_material_overrides(
                bare.clone(),
                &MaterialOverrides {
                    inclusion_sigma_s: 0.0,
                    c_axis_override: None,
                    alpha_axis_override: None,
                    edge_rounding_radius: 0.0,
                    stone_width_mm,
                },
                width,
            );
            assert_eq!(got, render, "{name} at {stone_width_mm} mm");
        }
    }
    // Sized differs from unsized, and an unknown name resolves to nothing.
    let sized = tilt_sweep_material(&[], None, "Emerald", 10.87, &planes).expect("resolves");
    let unsized_ = tilt_sweep_material(&[], None, "Emerald", 0.0, &planes).expect("resolves");
    assert_ne!(sized.absorption_path_scale, unsized_.absorption_path_scale);
    assert!(tilt_sweep_material(&[], None, "No Such Stone", 10.87, &planes).is_none());
}
use crate::{ActivityModel, MainWindow, TiltModel, gui::editor::Withheld};
use crate::harness_support::refuse_next_thread;
use pleochroma::{color::metrics::WorkerSpawnError, optics::materials::GemMaterial};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use pleochroma_solid::preview::StoneGeometryBuf;
use slint::{ComponentHandle, Model};
use std::io;

/// The light of the picture is no part of the key of a sweep; the stone and its material are.
#[test]
fn changing_the_light_leaves_the_tilt_curves_current() {
    use crate::bridge::render_thread::RenderContext;
    use pleochroma::optics::LightingPreset;
    use std::sync::{Arc, Mutex};

    let key_for = |ctx: RenderContext| key_of(&Mutex::new(ctx));
    let first = key_for(RenderContext::default());
    let relit = key_for(RenderContext {
        lighting_preset: LightingPreset::DarkSpotlight,
        exposure: 2.0,
        head_shadow_deg: 25.0,
        ..RenderContext::default()
    });
    assert!(relit == first);

    let mut planes = RenderContext::default().active_planes.to_vec();
    planes.pop().expect("the default stone has planes");
    let recut = key_for(RenderContext {
        active_planes: Arc::new(planes),
        ..RenderContext::default()
    });
    assert!(recut != first);

    let other_material = key_for(RenderContext {
        material_name: "Zircon".to_owned(),
        ..RenderContext::default()
    });
    assert!(other_material != first);
}

#[test]
fn the_curves_carry_the_name_of_the_material_they_were_swept_in() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = SweepState::new();
        let model = ui.global::<TiltModel>();
        let name = || model.get_curves_material();
        assert_eq!(name(), "");

        land(&ui, &state, key("Ruby", 42), axes(50.0, true));
        assert_eq!(name(), "Ruby");

        state.withdraw(&ui);
        assert_eq!(name(), "Ruby");
        assert!(model.get_curves_stale());

        let late = landing(&state, key("Diamond", 42), axes(60.0, true));
        state.lock().withdraw();
        late.apply(&ui);
        assert_eq!(name(), "Ruby");

        land(&ui, &state, key("Diamond", 42), axes(60.0, true));
        assert_eq!(name(), "Diamond");
        assert!(!model.get_curves_stale());

        land(&ui, &state, key("Diamond", 43), axes(0.0, false));
        assert_eq!(name(), "");
        assert_eq!(model.get_graph_brilliance_extra_axes().row_count(), 0);
    });
}

#[test]
fn curves_that_describe_the_stone_are_not_swept_again() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ctx = measurable("Ruby");
        let state = SweepState::new();
        land(&ui, &state, key_of(&ctx), axes(50.0, true));
        let model = ui.global::<TiltModel>();
        model.set_curves_stale(true);

        super::handle_request_tilt_profile_axes(&ui, &ctx, &state, false);

        assert!(state.lock().is_newest(1), "no sweep was launched");
        assert!(!model.get_extra_axes_loading());
        assert!(!model.get_curves_stale());
        assert_eq!(model.get_curves_material(), "Ruby");
    });
}

#[test]
fn a_refused_sweep_worker_says_so_and_the_next_sweep_is_queued() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (state, jobs) = recording();
        let launched = launches(&ui);
        let finished = Calls::<i32>::default();
        ui.global::<ActivityModel>()
            .on_finish_external(finished.sink());
        let model = ui.global::<TiltModel>();

        let fault = refuse_next_thread("tilt-sweep");
        request_axes_for_stone(&ui, &measurable("Diamond"), &state, None, false);
        assert!(fault.reached());
        assert_eq!(launched.get(), 1);
        assert!(!model.get_extra_axes_loading());
        assert!(model.get_curves_stale());
        assert_eq!(finished.take(), [1]);

        request_axes_for_stone(&ui, &measurable("Ruby"), &state, None, false);
        let job = jobs.recv_timeout(GUARD).expect("the job is queued");
        assert_eq!(job.request.key.material.name, "Ruby");
        assert!(model.get_extra_axes_loading());
        assert_eq!(finished.take(), [] as [i32; 0]);
    });
}

/// A sweep that failed is not under way: the normal request for the same stone launches it.
#[test]
fn a_sweep_that_failed_is_launched_again_by_the_next_request() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let (state, jobs) = recording();
        let ctx = measurable("Diamond");

        let fault = refuse_next_thread("tilt-sweep");
        request_axes_for_stone(&ui, &ctx, &state, None, false);
        assert!(fault.reached());

        request_axes_for_stone(&ui, &ctx, &state, None, false);
        let job = jobs.recv_timeout(GUARD).expect("the job is queued");
        assert!(job.request.key == key_of(&ctx));
        assert!(ui.global::<TiltModel>().get_extra_axes_loading());
    });
}

/// A finished stone that was solved for a design the editor has since left must not
/// launch a sweep -- that would bump the sweep generation and supersede the newer edit's
/// own sweep. A design that does not solve marks the curves stale instead of sweeping the
/// half-cut stone; a good outcome sweeps as before.
#[test]
fn a_stale_stone_launches_no_sweep_and_an_unsolvable_one_marks_the_curves_stale() {
    assert_eq!(axes_step(Err(Withheld::Stale)), AxesStep::Skip);
    assert_eq!(
        axes_step(Err(Withheld::Displaced)),
        AxesStep::Skip,
        "a displaced solve says nothing about the design: no sweep, no stale curves"
    );
    assert_eq!(
        axes_step(Err(Withheld::Unsolvable(
            "tier C1 meets nothing".to_string()
        ))),
        AxesStep::MarkStale { told: None }
    );
    assert_eq!(axes_step(Ok(None)), AxesStep::Sweep(None));
    let stone = StoneGeometryBuf::default();
    assert_eq!(
        axes_step(Ok(Some(stone.clone()))),
        AxesStep::Sweep(Some(stone))
    );
    assert_eq!(axes_step(Err(Withheld::Busy)), AxesStep::Later);
    assert_eq!(axes_step(Err(Withheld::ViewportMoved)), AxesStep::Skip);
    assert_eq!(axes_step(Err(Withheld::WindowClosed)), AxesStep::Skip);
    assert_eq!(
        axes_step(Err(Withheld::NotStarted("x".into()))),
        AxesStep::MarkStale {
            told: Some("x".to_owned())
        }
    );
}

/// A skipped solve ends its own wait, never the wait of a newer request.
#[test]
fn a_displaced_wait_ends_with_the_badge() {
    let mut ledger = SweepLedger::default();
    let one = ledger.withdraw();
    assert!(end_of_skip(&ledger, Some(one)));
    assert!(!end_of_skip(&ledger, None));
    assert_eq!(ledger.request(&key("Diamond", 42), false), Wanted::Launch(2));
    assert!(!end_of_skip(&ledger, Some(one)));
}

/// A refused sweep, a superseded one and a finished one stay apart.
#[test]
fn a_sweep_that_could_not_start_is_no_empty_sweep() {
    let Swept::Axes(four) = swept(Ok(Some(axes(50.0, true)))) else {
        panic!("a whole sweep")
    };
    assert_eq!(four.len(), 4);
    assert!(matches!(swept(Ok(None)), Swept::Superseded));
    let refused = WorkerSpawnError {
        kind: io::ErrorKind::WouldBlock,
        message: "no more threads".into(),
    };
    let Swept::NotStarted(why) = swept(Err(refused)) else {
        panic!("a refused sweep")
    };
    assert_eq!(why, "could not start a pose worker thread: no more threads");
}

/// A solve that could not start marks the curves out of date; a closed window and a viewport
/// that changed hands draw nothing.
#[test]
fn a_sweep_without_a_worker_marks_the_curves_out_of_date() {
    assert_eq!(
        axes_step(Err(Withheld::NotStarted("x".into()))),
        AxesStep::MarkStale {
            told: Some("x".to_owned())
        }
    );
    for withheld in [Withheld::WindowClosed, Withheld::ViewportMoved] {
        assert_eq!(axes_step(Err(withheld.clone())), AxesStep::Skip, "{withheld:?}");
    }
}

/// A solve that could not start marks the curves and carries the sentence still to be told.
#[test]
fn a_sweep_without_a_worker_says_so_and_marks_the_curves() {
    assert_eq!(
        axes_step(Err(Withheld::NotStarted("x".into()))),
        AxesStep::MarkStale {
            told: Some("x".to_owned())
        }
    );
    assert_eq!(
        axes_step(Err(Withheld::Unsolvable("y".into()))),
        AxesStep::MarkStale { told: None }
    );
    assert_eq!(axes_step(Err(Withheld::WindowClosed)), AxesStep::Skip);
}

/// A superseded sweep stops at its next pose batch instead of running
/// all 721 poses. Fails on a sweep that checks supersession only after the last pose.
#[test]
fn a_superseded_sweep_stops_before_the_last_pose() {
    use super::sweep_all_axes_while;
    use pleochroma::{
        color::metrics::{FinishedStone, PROFILE_AZIMUTHS_DEG, TILT_ANGLES_DEG},
        geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    };
    use std::cell::Cell;
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::all_materials()[0].clone();
    let stone = || FinishedStone::polished(StoneGeometry::planes_only(&planes));
    assert!(matches!(
        sweep_all_axes_while(stone(), &material, &mut |_| false),
        Swept::Superseded
    ));
    let asked = Cell::new(0_usize);
    let result = sweep_all_axes_while(stone(), &material, &mut |_| {
        asked.set(asked.get() + 1);
        asked.get() < 5
    });
    assert!(matches!(result, Swept::Superseded), "the stop ends the sweep");
    assert!(
        asked.get() < PROFILE_AZIMUTHS_DEG.len() * TILT_ANGLES_DEG.len(),
        "{} of the poses were asked after the stop",
        asked.get()
    );
}

/// The step gets every pose in order, and its answer stops the sweep.
#[test]
fn a_sweep_reports_its_poses_in_order() {
    use super::sweep_all_axes_while;
    use pleochroma::{
        color::metrics::{FinishedStone, SweepProgress, total_evaluations},
        geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let stone = || FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let mut seen: Vec<SweepProgress> = Vec::new();
    assert!(matches!(
        sweep_all_axes_while(stone(), &material, &mut |progress| {
            seen.push(progress);
            true
        }),
        Swept::Axes(_)
    ));
    assert_eq!(total_evaluations(), 721);
    assert_eq!(seen.len(), 721);
    for (at, progress) in seen.iter().enumerate() {
        assert_eq!((progress.done, progress.total), (at, 721));
    }
    assert!(matches!(
        sweep_all_axes_while(stone(), &material, &mut |progress| progress.done < 5),
        Swept::Superseded
    ));
}

#[test]
fn ready_stones_copy_only_matching_measurements() {
    use super::{CurveDataCopy, curve_data_copy};
    use crate::gui::tilt::measurements::TiltMeasurements;

    let axes = vec![[12.5; 181]; 4];
    let measured =
        TiltMeasurements::full(&axes, &axes, &axes, None).expect("complete curves validate");
    for finished in [Ok(None), Ok(Some(StoneGeometryBuf::default()))] {
        let wanted = finished.as_ref().expect("the stone is ready").as_ref();
        let copied = curve_data_copy(&finished, |stone| {
            assert_eq!(stone, wanted);
            Some(measured.clone())
        });
        let CurveDataCopy::Copy(copied) = copied else {
            panic!("the current measurement should be copied");
        };
        assert_eq!(copied.csv(), measured.csv());

        let missing = curve_data_copy(&finished, |stone| {
            assert_eq!(stone, wanted);
            None
        });
        assert!(matches!(
            missing,
            CurveDataCopy::Tell(sentence) if sentence == "Current measured tilt data is unavailable."
        ));
    }
}

/// The copied tilt data is offered only for the stone and material it
/// was measured for. A sweep of another geometry or of an edited material under the same name is
/// refused, never copied as the current data.
#[test]
fn measurements_are_offered_only_for_the_key_they_were_measured_for() {
    use crate::gui::tilt::measurements::TiltMeasurements;
    let axes = vec![[12.5; 181]; 4];
    let measured =
        TiltMeasurements::full(&axes, &axes, &axes, None).expect("complete curves validate");
    let current = key("Diamond", 42);
    let installed = [(&current, &measured)];
    let (csv, _) = super::measurements_for_key(installed.into_iter(), &current)
        .expect("the measured key is served")
        .csv();
    assert_eq!(csv.lines().count(), 725);

    let mut moved = current.clone();
    moved.planes_hash += 1;
    assert!(
        super::measurements_for_key(installed.into_iter(), &moved).is_none(),
        "another stone"
    );

    let mut edited_material = current.clone();
    edited_material.material.birefringence_delta += 0.01;
    assert!(
        super::measurements_for_key(installed.into_iter(), &edited_material).is_none(),
        "an edited material"
    );
    assert!(
        super::measurements_for_key(std::iter::empty(), &current).is_none(),
        "nothing measured"
    );
}
