//! A job's own sample count or bounce cap that is not a step of the dialog's slider and pills
//! stays until the person picks a step, and picking the step the control already showed (the
//! nearest one) replaces it. Also what the editor refuses before the render.

use super::{
    fixtures::{Sweep, seed_of, still_of, video},
    footer::first_picture_field,
    seed::{
        Controls, SESSION, Seed, controls_of, edit_from_controls, publish_notes, publish_static,
        ray_samples_of, size_of, step_pending, write_controls,
    },
    wiring,
};
use crate::{
    bridge::render_thread::RenderContext,
    settings::model::{RemoteAvailability, nearest_bounce_cap},
};
use pleochroma::renderer::engine::AA_TAP_CHOICES;
use pleochroma_render_jobs::{JobKind, state::JobState, tilt};
use slint::ComponentHandle as _;

#[test]
fn the_axis_hint_states_that_stored_axes_keep_their_order() {
    let text = pleochroma_cut_test_support::app_source::parts_text(
        "ui/components/render_jobs/job_edit_dialog.slint",
    );
    assert!(
        text.contains("An existing job's axes keep their stored order"),
        "the dialog's axis chips must say how the play order works"
    );
}

/// A seed of a still whose own values are `samples` and `bounces`.
fn seed_with(samples: u32, bounces: u32) -> Seed {
    let mut job = still_of(RenderContext::default(), false);
    job.set_samples_per_pixel(samples);
    job.scene.max_bounces = bounces;
    seed_of(job, JobState::Queued)
}

/// An untouched dialog keeps the job's own off-ladder values.
#[test]
fn an_untouched_dialog_keeps_the_custom_sample_count_and_bounce_cap() {
    let seed = seed_with(100, 10);
    let edit = edit_from_controls(&seed, &seed.controls.clone()).expect("an edit");
    assert_eq!(edit.samples_per_pixel, None);
    assert_eq!(edit.max_bounces, None);
}

/// Picking the slider step nearest to a custom sample count replaces the count.
#[test]
fn picking_the_nearest_step_replaces_a_custom_sample_count() {
    let seed = seed_with(100, 8);
    let mut now = seed.controls.clone();
    now.picked.samples = true;
    assert_ne!(now, seed.controls, "the pick is an edit of the dialog");
    let edit = edit_from_controls(&seed, &now).expect("an edit");
    assert_eq!(edit.samples_per_pixel, Some(1_u32 << now.sample_exponent));
    assert_eq!(edit.max_bounces, None);
}

/// The same for the bounce pills.
#[test]
fn picking_the_nearest_pill_replaces_a_custom_bounce_cap() {
    let seed = seed_with(128, 10);
    let mut now = seed.controls.clone();
    now.picked.bounces = true;
    let edit = edit_from_controls(&seed, &now).expect("an edit");
    assert_eq!(edit.max_bounces, Some(nearest_bounce_cap(now.bounce_index)));
    assert_eq!(edit.samples_per_pixel, None);
}

/// The job editor refuses a custom size with the direct export's verdict, not only the later
/// check of the job file.
#[test]
fn the_editor_refuses_a_size_with_the_direct_exports_verdict() {
    use crate::{
        bridge::export_thread::validate_export_params, settings::model::output_size_problem,
    };
    let seed = seed_with(128, 8);
    for (side, expected) in [
        (8_i32, "Minimum export size"),
        (9000, "Maximum export size"),
    ] {
        let mut now = seed.controls.clone();
        now.size_preset = 2;
        now.custom_width = side;
        now.custom_height = side;
        let refusal = edit_from_controls(&seed, &now).expect_err("a size the export refuses");
        assert!(refusal.contains(expected), "{refusal}");
        let side = side.cast_unsigned();
        assert_eq!(
            Some(refusal),
            output_size_problem(side, side, false),
            "the editor says what the validator says"
        );
        let direct = validate_export_params(side.cast_signed(), side.cast_signed(), 8, 8)
            .expect_err("the direct export refuses it too");
        assert_eq!(Some(direct), output_size_problem(side, side, false));
    }
    let mut ok = seed.controls.clone();
    ok.size_preset = 2;
    ok.custom_width = 64;
    ok.custom_height = 48;
    assert_eq!(
        edit_from_controls(&seed, &ok).expect("allowed").size,
        Some((64, 48))
    );
}

/// The custom size fields are read for the custom size alone, and a job's size picks its pill.
#[test]
fn a_size_field_that_is_not_used_is_not_read() {
    let seed = seed_with(128, 8);
    let sized = |preset: i32, width: i32, height: i32| {
        let mut now = seed.controls.clone();
        now.size_preset = preset;
        now.custom_width = width;
        now.custom_height = height;
        now
    };
    assert_eq!(size_of(&sized(0, -5, 600), false), Ok((1920, 1080)));
    assert_eq!(
        size_of(&sized(2, -5, 600), false),
        Err("The size must be a positive number.".to_owned())
    );
    assert_eq!(size_of(&sized(2, 801, 601), true), Ok((800, 600)));

    for (width, height, preset) in [(3840_u32, 2160_u32, 1), (640, 480, 2)] {
        let mut job = seed.job.clone();
        job.scene.width = width;
        job.scene.height = height;
        let controls = controls_of(&job, &seed.materials);
        assert_eq!(controls.size_preset, preset, "{width} x {height}");
        assert_eq!(
            (controls.custom_width, controls.custom_height),
            (width.cast_signed(), height.cast_signed())
        );
    }
}

/// The editor holds a video to the video minimum and even sizes, a still to the still minimum.
#[test]
fn the_editor_holds_a_video_to_the_video_size_rule() {
    use crate::settings::model::MIN_VIDEO_DIM;
    let tilted = video_seed(&[0]);
    let still = seed_with(128, 8);
    let size = |seed: &Seed, preset: i32, width: i32, height: i32| {
        let mut now = seed.controls.clone();
        now.size_preset = preset;
        now.custom_width = width;
        now.custom_height = height;
        edit_from_controls(seed, &now).map(|edit| edit.size)
    };
    let pixels = MIN_VIDEO_DIM - 2;
    let small = pixels.cast_signed();
    let refused = size(&tilted, 2, small, small).expect_err("too small for a video");
    assert!(refused.contains("video size"), "{refused}");
    assert_eq!(size(&still, 2, small, small), Ok(Some((pixels, pixels))));
    assert_eq!(size(&tilted, 2, 501, 723), Ok(Some((500, 722))));
    for seed in [&tilted, &still] {
        assert_eq!(
            size(seed, 2, -1, 64),
            Err("The size must be a positive number.".to_owned())
        );
    }
    assert_eq!(size(&tilted, 0, small, small), Ok(Some((1920, 1080))));
    assert_eq!(size(&tilted, 1, small, small), Ok(Some((3840, 2160))));
}

/// A job on the ladder has nothing to replace, so a stray flag edits nothing.
#[test]
fn a_pick_on_a_job_that_is_on_the_ladder_changes_nothing() {
    let seed = seed_with(128, 8);
    let mut now = seed.controls.clone();
    now.picked.samples = true;
    now.picked.bounces = true;
    let edit = edit_from_controls(&seed, &now).expect("an edit");
    assert_eq!(edit.samples_per_pixel, None);
    assert_eq!(edit.max_bounces, None);
}

/// A seed of a queued tilt video over `axes` (in play order), 0 to 2 degrees by 2.
fn video_seed(axes: &[u32]) -> Seed {
    let job = video(Sweep {
        axes: axes.to_vec(),
        start: 0.0,
        end: 2.0,
        step: 2.0,
    });
    seed_of(job, JobState::Queued)
}

/// An existing tilt video keeps its stored axis order through the dialog and a round trip
/// through `JobEdit::apply`. A video stored Z then X ([2, 0]) with
/// axis 1 ticked becomes [2, 0, 1]: the kept axes in their old order, the new one appended. A
/// fixed-order editor (ascending [0, 1, 2] or [0, 2, 1]) would reorder Z and X.
#[test]
fn axes_order_of_an_existing_video_is_kept_and_new_axes_append() {
    let seed = video_seed(&[2, 0]);
    let mut now = seed.controls.clone();
    now.axes[1] = true;
    assert_ne!(
        now, seed.controls,
        "ticking an axis is an edit of the dialog"
    );
    let edit = edit_from_controls(&seed, &now).expect("an edit");
    assert_eq!(
        edit.axes,
        Some(vec![2, 0, 1]),
        "the stored order stays, the newly ticked axis plays after it"
    );
    let applied = edit.apply(&seed.job).expect("the edit applies");
    let order: Vec<u32> = applied
        .video()
        .expect("still a tilt video")
        .axes_iter()
        .collect();
    assert_eq!(order, vec![2, 0, 1], "the saved job keeps the order");
    let untouched = edit_from_controls(&seed, &seed.controls.clone()).expect("no edit");
    assert_eq!(untouched.axes, None, "nothing ticked leaves the axes alone");
    let kept: Vec<u32> = untouched
        .apply(&seed.job)
        .expect("the empty edit applies")
        .video()
        .expect("still a tilt video")
        .axes_iter()
        .collect();
    assert_eq!(kept, vec![2, 0], "an untouched round trip keeps Z then X");
}

#[test]
fn the_editor_refuses_a_name_before_the_render() {
    let seed = seed_with(128, 8);
    let mut now = seed.controls.clone();
    now.file_name = "ring: final".to_owned();
    assert_eq!(
        edit_from_controls(&seed, &now).err(),
        Some("The file name cannot contain \":\".".to_owned())
    );

    let video = video_seed(&[0]);
    let mut now = video.controls.clone();
    now.video_name = "..".to_owned();
    assert_eq!(
        edit_from_controls(&video, &now).err(),
        Some("The video name cannot end with a dot or a space.".to_owned())
    );

    let mut stored = seed_with(128, 8);
    stored.job.output = "out/a:b.png".to_owned();
    stored.controls = controls_of(&stored.job, &stored.materials);
    let mut now = stored.controls.clone();
    now.label = "x".to_owned();
    let edit = edit_from_controls(&stored, &now).expect("an untouched name is not judged");
    assert_eq!(edit.output, None);
}

#[test]
fn an_untouched_or_respelled_step_keeps_the_stored_step() {
    const RANGE: &str = "The tilt step must be between 0.01 and 5 degrees.";
    let stored = f64::from(0.1_f32);
    let mut seed = video_seed(&[0]);
    if let JobKind::TiltVideo(video) = &mut seed.job.kind {
        video.step_deg = stored;
    }
    seed.controls = controls_of(&seed.job, &seed.materials);
    assert_eq!(seed.controls.step_text, "0.1");
    let with = |change: &dyn Fn(&mut Controls)| {
        let mut now = seed.controls.clone();
        change(&mut now);
        now
    };
    let sweep = |now: &Controls| edit_from_controls(&seed, now).map(|edit| edit.sweep);
    let field = |now: &Controls| first_picture_field(&seed.controls, now, false, true);
    let kept_bits = |now: &Controls| {
        let (start, end, step) = sweep(now).expect("an edit").expect("a sweep");
        assert_eq!((start, end), (0.0, 3.0));
        assert_eq!(step.to_bits(), stored.to_bits());
    };

    let untouched = with(&|_| {});
    assert_eq!(sweep(&untouched), Ok(None));
    assert_eq!(field(&untouched), None);
    let longer = with(&|c| c.end_deg = 3);
    kept_bits(&longer);
    assert_eq!(field(&longer), Some("sweep"));
    let comma = with(&|c| c.step_text = "0,1".to_owned());
    assert_eq!(sweep(&comma), Ok(None));
    assert_eq!(field(&comma), None);
    let respelled = with(&|c| {
        c.step_text = "0.10".to_owned();
        c.end_deg = 3;
    });
    kept_bits(&respelled);
    assert_eq!(field(&respelled), Some("sweep"));
    let other = with(&|c| c.step_text = "0,2".to_owned());
    assert_eq!(sweep(&other), Ok(Some((0.0, 2.0, 0.2))));
    assert_eq!(field(&other), Some("sweep"));
    for text in ["abc", "30"] {
        let wrong = with(&|c| c.step_text = text.to_owned());
        assert_eq!(sweep(&wrong), Err(RANGE.to_owned()), "{text}");
        assert_eq!(field(&wrong), Some("sweep"), "{text}");
    }
}

#[test]
fn the_editor_takes_the_steps_the_label_promises() {
    let seed = video_seed(&[0]);
    let sweep = |text: &str| {
        let mut now = seed.controls.clone();
        now.step_text = text.to_owned();
        edit_from_controls(&seed, &now).map(|edit| edit.sweep)
    };
    for (text, step) in [("0.01", 0.01), ("0.1", 0.1), ("5.0", 5.0)] {
        assert_eq!(sweep(text), Ok(Some((0.0, 2.0, step))), "{text}");
    }
    for text in ["0.009", "5.01", "30", "0", "-1", "NaN", "inf"] {
        assert_eq!(
            sweep(text),
            Err("The tilt step must be between 0.01 and 5 degrees.".to_owned()),
            "{text}"
        );
    }
}

#[test]
fn a_job_with_a_larger_step_keeps_it_until_the_step_changes() {
    let mut seed = video_seed(&[0]);
    if let JobKind::TiltVideo(video) = &mut seed.job.kind {
        video.start_deg = -90.0;
        video.end_deg = 90.0;
        video.step_deg = 10.0;
        video.total_frames = 19;
    }
    seed.controls = controls_of(&seed.job, &seed.materials);
    let with = |change: &dyn Fn(&mut Controls)| {
        let mut now = seed.controls.clone();
        change(&mut now);
        edit_from_controls(&seed, &now)
    };

    let renamed = with(&|c| c.label = "x".to_owned()).expect("an edit");
    assert_eq!(renamed.sweep, None);
    assert!(renamed.apply(&seed.job).is_ok());
    let shorter = with(&|c| c.end_deg = 80).expect("an edit");
    assert_eq!(shorter.sweep, Some((-90.0, 80.0, 10.0)));
    assert_eq!(
        with(&|c| c.step_text = "20".to_owned()).map(|edit| edit.sweep),
        Err("The tilt step must be between 0.01 and 5 degrees.".to_owned())
    );
}

/// [`video_seed`] over one axis with the sweep from `start` to `end` by `step`.
fn swept_seed(start: f64, end: f64, step: f64) -> Seed {
    let mut seed = video_seed(&[0]);
    if let JobKind::TiltVideo(video) = &mut seed.job.kind {
        video.start_deg = start;
        video.end_deg = end;
        video.step_deg = step;
        video.total_frames = u32::try_from(tilt::pose_count(&[0], start, end, step))
            .expect("the sweep counts");
    }
    seed.controls = controls_of(&seed.job, &seed.materials);
    seed
}

#[test]
fn changing_one_end_of_the_sweep_keeps_the_other_parts_exactly() {
    let seed = swept_seed(-12.5, 25.0, 0.125);
    let with = |change: &dyn Fn(&mut Controls)| {
        let mut now = seed.controls.clone();
        change(&mut now);
        edit_from_controls(&seed, &now).expect("an edit")
    };
    let longer = with(&|c| c.end_deg = 30);
    assert_eq!(longer.sweep, Some((-12.5, 30.0, 0.125)));
    let applied = longer.apply(&seed.job).expect("the edit applies");
    assert_eq!(applied.video().expect("a video").total_frames, 341);
    assert_eq!(
        with(&|c| c.start_deg = -10).sweep,
        Some((-10.0, 25.0, 0.125))
    );
    assert_eq!(
        with(&|c| c.step_text = "0.1".to_owned()).sweep,
        Some((-12.5, 25.0, 0.1))
    );
    let same_step = with(&|c| {
        c.end_deg = 30;
        c.step_text = "0.125".to_owned();
    });
    assert_eq!(same_step.sweep, Some((-12.5, 30.0, 0.125)));
}

#[test]
fn an_untouched_sweep_writes_nothing() {
    let seed = swept_seed(-12.5, 25.0, 0.125);
    let mut now = seed.controls.clone();
    now.label = "x".to_owned();
    let edit = edit_from_controls(&seed, &now).expect("an edit");
    assert_eq!(edit.sweep, None);
    let applied = edit.apply(&seed.job).expect("the edit applies");
    let video = applied.video().expect("a video");
    assert_eq!(
        [video.start_deg, video.end_deg, video.step_deg].map(f64::to_bits),
        [-12.5_f64, 25.0, 0.125].map(f64::to_bits)
    );
}

#[test]
fn a_frame_rate_off_the_pills_selects_none_and_stays() {
    let at = |fps: u32| {
        let mut seed = video_seed(&[0]);
        if let JobKind::TiltVideo(video) = &mut seed.job.kind {
            video.fps = fps;
        }
        seed.controls = controls_of(&seed.job, &seed.materials);
        seed
    };
    for (fps, index) in [(24, 0), (25, -1), (30, 1), (60, 2)] {
        assert_eq!(at(fps).controls.fps_index, index, "{fps}");
    }
    let seed = at(25);
    let mut now = seed.controls.clone();
    now.label = "x".to_owned();
    assert_eq!(edit_from_controls(&seed, &now).expect("an edit").fps, None);
    now.fps_index = 1;
    assert_eq!(
        edit_from_controls(&seed, &now).expect("an edit").fps,
        Some(30)
    );
}

#[test]
fn only_the_steps_own_sentence_waits_for_the_typing() {
    const RANGE: &str = "The tilt step must be between 0.01 and 5 degrees.";
    let now = |text: &str| {
        let mut now = video_seed(&[0]).controls;
        now.step_text = text.to_owned();
        now
    };
    for (text, held, refusal, pending) in [
        ("0", true, Some(RANGE), true),
        ("", true, Some(RANGE), true),
        ("0", false, Some(RANGE), false),
        ("30", true, Some(RANGE), false),
        ("0", true, None, false),
        ("0", true, Some("The video name is empty."), false),
    ] {
        assert_eq!(
            step_pending(&now(text), held, refusal),
            pending,
            "{text:?} {held} {refusal:?}"
        );
    }
}

#[test]
fn typing_a_small_step_shows_no_error_on_the_way() {
    const RANGE: &str = "The tilt step must be between 0.01 and 5 degrees.";
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window is built");
        let seed = video_seed(&[0]);
        write_controls(&ui, &seed.controls);
        publish_static(&ui, &seed);
        SESSION.set(Some(seed));
        let job = ui.global::<crate::JobEditModel>();
        let read = |text: &str, held: bool| {
            job.set_step_text(text.into());
            job.set_step_held(held);
            wiring::refresh(&ui);
            (
                job.get_message().to_string(),
                job.get_step_unfinished(),
                job.get_can_save(),
                job.get_can_save_as_new(),
            )
        };
        let waiting = (String::new(), true, false, false);
        let fine = (String::new(), false, true, true);
        let refused = (RANGE.to_owned(), false, false, false);
        assert_eq!(read("0", true), waiting);
        assert_eq!(read("0.", true), waiting);
        assert_eq!(read("0.2", true), fine);
        assert_eq!(read("0.25", true), fine);
        assert_eq!(read("0", false), refused);
        assert_eq!(read("30", true), refused);

        job.set_video_name("".into());
        let (message, unfinished, ..) = read("0", true);
        assert_eq!(message, "The video name is empty.");
        assert!(!unfinished);

        wiring::close(&ui);
        assert!(!job.get_step_held());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_sample_line_of_a_ray_traced_job_follows_the_tap_table() {
    for (index, taps) in (0_i32..).zip(AA_TAP_CHOICES) {
        assert_eq!(ray_samples_of(index), i32::from(taps), "{index}");
    }
    assert_eq!(ray_samples_of(-1), 1);
    assert_eq!(ray_samples_of(4), 1);

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window is built");
        let seed = seed_with(128, 8);
        let mut now = seed.controls.clone();
        now.ray_taps_index = 2;
        publish_notes(&ui, &seed, &now, RemoteAvailability::NONE, 1);
        assert_eq!(
            ui.global::<crate::JobEditModel>().get_ray_samples(),
            i32::from(AA_TAP_CHOICES[2])
        );
    });
}

#[test]
fn rust_sends_the_jobs_own_counts_as_numbers() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = crate::MainWindow::new().expect("the window is built");
        let job = ui.global::<crate::JobEditModel>();
        let sent = |seed: &Seed, now: &Controls| {
            publish_notes(&ui, seed, now, RemoteAvailability::NONE, 1);
            (
                job.get_samples_from_job(),
                job.get_job_samples(),
                job.get_bounces_from_job(),
                job.get_job_bounces(),
            )
        };
        let own = seed_with(100, 10);
        assert_eq!(sent(&own, &own.controls), (true, 100, true, 10));
        let mut picked = own.controls.clone();
        picked.picked.samples = true;
        picked.picked.bounces = true;
        assert_eq!(sent(&own, &picked), (false, 100, false, 10));
        let on_ladder = seed_with(128, 8);
        assert_eq!(
            sent(&on_ladder, &on_ladder.controls),
            (false, 128, false, 8)
        );
    });
}
