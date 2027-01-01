//! The one door a comparison is opened through: what it opens, what it refuses, where a
//! refusal is told and what a window that cannot be shown costs.

use super::*;
use crate::{
    gui::{
        editor::{
            callbacks,
            compare::{
                entries::{Entry, Opening, Refusal, open, refused, try_open},
                host,
                origins::VariantSide,
                wiring::shown_window,
            },
        },
        messages::dismiss_test_window,
    },
    harness_support::refuse_next_window,
};
use pleochroma_editor::{
    compare_view::origins::{NO_OPTIMIZE_RESULT, Reference},
    snapshot::{DesignSnapshot, NO_BASELINE, SnapshotOrigin},
    trials::EDITOR_BUSY_TEXT,
};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Two fixed designs with these labels.
fn fixed_pair(first: &str, second: &str) -> Entry {
    Entry::Pair(Box::new([
        VariantSide::fixed(proposal(3), first.to_owned()),
        VariantSide::fixed(proposal(4), second.to_owned()),
    ]))
}

/// Both surfaces over `design`, with solve threads that refuse.
fn quiet_bench(design: Design) -> Bench {
    release_all();
    let bench = bench(design);
    refuse_solves();
    bench
}

fn picture() -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::new(8, 8))
}

/// The message on screen and its kind.
fn message(ui: &MainWindow) -> (String, String) {
    (
        ui.get_toast_message().to_string(),
        ui.get_toast_type().to_string(),
    )
}

fn pose_of(surface: Surface) -> Option<CameraPose> {
    with_live_on(surface, |live| live.pose()).and_then(|(_, pose)| pose)
}

fn assert_window_shows(bench: &Bench, before: &str, after: &str) {
    let model = bench.window.global::<CompareModel>();
    assert!(model.get_is_open());
    assert_eq!(model.get_before_label(), before);
    assert_eq!(model.get_after_label(), after);
    assert_eq!(model.get_before_image().size().width, 0);
    assert_eq!(model.get_after_image().size().width, 0);
    let not_started = comparison_failed_text(SolveFailure::NotStarted, CompareOrigin::Snapshot);
    assert_eq!(model.get_status(), not_started.as_str());
    assert!(!model.get_can_keep());
}

#[test]
fn the_door_opens_or_says_why_not() {
    on_ui_thread(|| {
        // Two fixed designs.
        let bench = quiet_bench(proposal(0));
        bench
            .deps
            .render_ctx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .yaw = 0.75;
        let asked = |deps: &CompareDeps, entry| try_open(deps, entry, Opening::Asked);
        assert_eq!(asked(&bench.deps, fixed_pair("Trial 3", "Trial 4")), Ok(()));
        assert_window_shows(&bench, "Trial 3", "Trial 4");
        let yaw = pose_of(Surface::Window).map(|pose| pose.yaw);
        assert_eq!(yaw, Some(0.75));

        // A Baseline, and none.
        let bench = quiet_bench(proposal(0));
        callbacks::install_baseline(DesignSnapshot {
            design: proposal(1),
            solved: None,
            label: "Start".to_owned(),
            origin: SnapshotOrigin::Taken,
        });
        assert_eq!(asked(&bench.deps, Entry::Baseline), Ok(()));
        assert_window_shows(&bench, "Baseline \"Start\"", "Current Design");

        let bench = quiet_bench(proposal(0));
        let refusals = [
            (Entry::Baseline, NO_BASELINE),
            (Entry::Optimize(Reference::Current), NO_OPTIMIZE_RESULT),
        ];
        for (entry, reason) in refusals {
            let expected = Err(Refusal::Because(reason.to_owned()));
            assert_eq!(asked(&bench.deps, entry), expected);
        }
        assert_eq!(live_ids(), [None, None]);

        // A state that another callback holds: told by `open`, answered by `try_open`.
        {
            let _held = bench.deps.state.borrow_mut();
            let expected = Err(Refusal::Because(EDITOR_BUSY_TEXT.to_owned()));
            assert_eq!(asked(&bench.deps, fixed_pair("Trial 3", "Trial 4")), expected);
            open(&bench.deps, fixed_pair("Trial 3", "Trial 4"));
        }
        assert_eq!(live_ids(), [None, None]);
        assert_eq!(
            message(&bench.ui),
            (EDITOR_BUSY_TEXT.to_owned(), "info".to_owned())
        );

        continues_from_the_camera_of_its_surface();
        release_all();
    });
}

/// A new session takes over the camera of the one it replaces, or the one the pane kept.
fn continues_from_the_camera_of_its_surface() {
    let bench = quiet_bench(proposal(0));
    show(
        Surface::Window,
        CompareOrigin::Snapshot,
        KeepGuard::ViewOnly,
        job(1),
    );
    host::change_pose(Surface::Window, |pose, _| CameraPose { yaw: 1.5, ..pose });
    let pair = fixed_pair("Trial 3", "Trial 4");
    assert_eq!(try_open(&bench.deps, pair, Opening::Asked), Ok(()));
    assert_eq!(pose_of(Surface::Window).map(|pose| pose.yaw), Some(1.5));

    let (design, outcome) = optimizable();
    let bench = quiet_bench(design);
    hold_result(&bench.deps, outcome);
    let (pane, _) = replace_live(pane_live());
    seed_pose(
        pane,
        CameraPose {
            roll: 0.0,
            yaw: 2.0,
            pitch: 0.45,
            distance: 2.4,
            pan: [0.0, 0.0],
        },
    );
    drop_embedded("");
    let entry = Entry::Optimize(Reference::Current);
    assert_eq!(try_open(&bench.deps, entry, Opening::Asked), Ok(()));
    assert_eq!(pose_of(Surface::Embedded).map(|pose| pose.yaw), Some(2.0));
}

#[test]
fn a_refused_reference_leaves_the_picker_on_the_shown_one() {
    on_ui_thread(|| {
        let (design, outcome) = optimizable();
        let bench = quiet_bench(design);
        let pane = bench.ui.global::<CompareModel>();
        show(
            Surface::Embedded,
            CompareOrigin::Optimize,
            KeepGuard::ViewOnly,
            job(1),
        );
        pane.set_before_image(picture());
        let shown = (live_ids(), pose_of(Surface::Embedded));
        let pick = || {
            dismiss_test_window(&bench.ui);
            pane.set_reference_index(1);
            pane.invoke_reference_changed(1);
        };
        let assert_refused = |reason: &str| {
            assert_eq!(pane.get_reference_index(), 0, "{reason}");
            assert_eq!(message(&bench.ui), (reason.to_owned(), "info".to_owned()));
            assert_eq!(pane.get_before_image().size().width, 8);
            assert_eq!((live_ids(), pose_of(Surface::Embedded)), shown);
        };

        pick();
        assert_refused(NO_OPTIMIZE_RESULT);
        {
            let _held = bench.deps.state.borrow_mut();
            pick();
        }
        assert_refused(EDITOR_BUSY_TEXT);

        hold_result(&bench.deps, outcome);
        callbacks::hold_original_before_retarget(proposal(1), None, "Start");
        pick();
        assert_eq!(pane.get_reference_index(), 1);
        assert_ne!(live_ids(), shown.0);
        let built_for = with_live_on(Surface::Embedded, |live| live.reference_index());
        assert_eq!(built_for.map(|(_, index)| index), Some(1));

        // A Retarget pane, and none.
        show(
            Surface::Embedded,
            CompareOrigin::Retarget,
            KeepGuard::ViewOnly,
            job(1),
        );
        for open_pane in [true, false] {
            if !open_pane {
                close_embedded_session();
            }
            let before = live_ids();
            pick();
            assert_eq!(pane.get_reference_index(), 1, "{open_pane}");
            assert_eq!(message(&bench.ui).0, "", "{open_pane}");
            assert_eq!(live_ids(), before, "{open_pane}");
        }
        release_all();
    });
}

#[test]
fn every_refusal_is_told_where_the_cutter_can_see_it() {
    on_ui_thread(|| {
        let bench = quiet_bench(proposal(0));
        let popped = bench.window.global::<CompareModel>();
        let pane = bench.ui.global::<CompareModel>();
        let show_both = || {
            dismiss_test_window(&bench.ui);
            for (surface, origin) in [
                (Surface::Window, CompareOrigin::Snapshot),
                (Surface::Embedded, CompareOrigin::Optimize),
            ] {
                show(surface, origin, KeepGuard::ViewOnly, job(1));
            }
            popped.set_after_image(picture());
            pane.set_after_image(picture());
            pane.set_optimizer_inline_open(true);
            pane.set_status("Shown".into());
            live_ids()
        };
        let pair = || fixed_pair("Trial 3", "Trial 4");
        let reason = || Refusal::Because("No reason.".to_owned());
        let optimize = || Entry::Optimize(Reference::Current);
        // The entry, the refusal, the pane's status once it is emptied, the message.
        let rows = [
            (Entry::Retarget, reason(), Some("No reason."), ("", "")),
            (optimize(), reason(), Some(""), ("No reason.", "warning")),
            (Entry::Baseline, reason(), None, ("No reason.", "info")),
            (pair(), reason(), None, ("No reason.", "info")),
            (optimize(), Refusal::Told, Some(""), ("", "")),
            (pair(), Refusal::Told, None, ("", "")),
        ];
        for (number, (entry, refusal, emptied, (text, kind))) in rows.into_iter().enumerate() {
            let ids = show_both();
            refused(&bench.ui, &entry, refusal);
            assert_eq!(popped.get_after_image().size().width, 8, "row {number}");
            if let Some(status) = emptied {
                assert_eq!(live_ids(), [ids[0], None], "row {number}");
                assert_eq!(pane.get_after_image().size().width, 0, "row {number}");
                assert!(!pane.get_optimizer_inline_open(), "row {number}");
                assert_eq!(pane.get_status(), status, "row {number}");
            } else {
                assert_eq!(live_ids(), ids, "row {number}");
                assert_eq!(pane.get_after_image().size().width, 8, "row {number}");
                assert_eq!(pane.get_status(), "Shown", "row {number}");
            }
            let (said, said_kind) = message(&bench.ui);
            assert_eq!(said, text, "row {number}");
            if !kind.is_empty() {
                assert_eq!(said_kind, kind, "row {number}");
            }
        }
        release_all();
    });
}

#[test]
fn a_compare_window_that_cannot_open_says_so_and_costs_nothing() {
    on_ui_thread(|| {
        let bench = quiet_bench(proposal(0));
        show(
            Surface::Window,
            CompareOrigin::Variants,
            KeepGuard::ViewOnly,
            job(1),
        );
        let popped = bench.window.global::<CompareModel>();
        popped.set_before_label("Old A".into());
        popped.set_after_label("Old B".into());
        popped.set_before_image(picture());
        popped.set_after_image(picture());
        popped.set_status("Old status".into());
        let ids = live_ids();

        let fault = refuse_next_window("CompareWindow");
        open(&bench.deps, fixed_pair("New A", "New B"));
        assert!(fault.reached());
        let (said, kind) = message(&bench.ui);
        assert!(
            said.starts_with("The Compare window could not be opened: "),
            "{said}"
        );
        assert_eq!(kind, "error");
        assert_eq!(popped.get_before_label(), "Old A");
        assert_eq!(popped.get_after_label(), "Old B");
        assert_eq!(popped.get_before_image().size().width, 8);
        assert_eq!(popped.get_after_image().size().width, 8);
        assert_eq!(popped.get_status(), "Old status");
        assert_eq!(live_ids(), ids);

        open(&bench.deps, fixed_pair("New A", "New B"));
        assert_window_shows(&bench, "New A", "New B");
        assert_ne!(live_ids(), ids);
        release_all();
    });
}

#[test]
fn the_window_is_made_once_and_shown_each_time() {
    on_ui_thread(|| {
        let (ui, deps) = main_only(proposal(0));
        let fault = refuse_next_window("CompareWindow");
        assert!(shown_window(&deps).is_err());
        assert!(fault.reached());
        assert_eq!(message(&ui).0, "");
        assert!(host::window().is_some_and(|window| !window.window().is_visible()));

        let first = shown_window(&deps).expect("the window is shown");
        first.global::<CompareModel>().set_before_label("mark".into());
        let second = shown_window(&deps).expect("the window is shown again");
        assert_eq!(second.global::<CompareModel>().get_before_label(), "mark");
        assert!(second.window().is_visible());

        // The pane needs no window.
        release_all();
        let (design, outcome) = optimizable();
        let (_ui, deps) = main_only(design);
        refuse_solves();
        hold_result(&deps, outcome);
        open(&deps, Entry::Optimize(Reference::Current));
        assert!(live_ids()[1].is_some());
        assert!(host::window().is_none());
        release_all();
    });
}
