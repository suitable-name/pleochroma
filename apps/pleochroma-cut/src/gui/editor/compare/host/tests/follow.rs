//! The window comparison follows the design and the Baseline.

use super::{
    super::{close_window, refuse_solves, seed_pose, with_live_on},
    *,
};
use crate::{
    CompareModel, GuideModel,
    gui::editor::{
        baseline, callbacks,
        compare::{
            entries::{Entry, Opening, Settling, open, open_landed},
            follow_design,
            origins::VariantSide,
        },
        design_moved,
    },
};
use pleochroma_cut_core::Edit;
use pleochroma_cut_ui_units::Calls;
use pleochroma_editor::{
    HistoryDesignId,
    compare_view::origins::Reference,
    guide::solving_events::COMPARE_WINDOW_OPENED,
    snapshot::{DesignSnapshot, NO_BASELINE, SnapshotOrigin},
};
use slint::SharedString;

fn hold_baseline(number: u64, label: &str) {
    callbacks::install_baseline(DesignSnapshot {
        design: proposal(number),
        solved: None,
        label: label.to_owned(),
        origin: SnapshotOrigin::Taken,
    });
}

/// The guide is open and every event it is told is recorded.
fn guide_events(ui: &MainWindow) -> Calls<SharedString> {
    let events = Calls::<SharedString>::default();
    let guide = ui.global::<GuideModel>();
    guide.set_open(true);
    guide.on_event(events.sink());
    events
}

fn design_id(bench: &Bench) -> HistoryDesignId {
    bench.deps.state.borrow().current_design_id()
}

fn session_id() -> Option<u64> {
    with_live_on(Surface::Window, |live| live.id).map(|(_, id)| id)
}

fn edit(bench: &Bench) {
    bench
        .deps
        .state
        .borrow_mut()
        .apply(Edit::SetPreformYOffset { y_offset: 0.1 })
        .expect("the edit applies");
}

/// The message on the main window and its kind.
fn message(ui: &MainWindow) -> (String, String) {
    (
        ui.get_toast_message().to_string(),
        ui.get_toast_type().to_string(),
    )
}

fn assert_closed(bench: &Bench) {
    assert_eq!(session_id(), None);
    assert!(!bench.window.global::<CompareModel>().get_is_open());
    assert!(!bench.window.window().is_visible());
}

fn assert_labels(bench: &Bench, before: &str) {
    let model = bench.window.global::<CompareModel>();
    assert!(model.get_is_open());
    assert_eq!(model.get_before_label(), before);
    assert_eq!(model.get_after_label(), "Current Design");
    assert_eq!(model.get_before_image().size().width, 0);
    assert_eq!(model.get_after_image().size().width, 0);
}

#[test]
fn the_window_is_built_again_for_the_moved_design() {
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        refuse_solves();
        let events = guide_events(&b.ui);
        hold_baseline(1, "Start");
        let follow = || follow_design(&b.ui, &design_id(&b));

        open(&b.deps, Entry::Baseline);
        assert_eq!(events.take(), [SharedString::from(COMPARE_WINDOW_OPENED)]);
        let first = session_id().expect("a session");
        seed_pose(first, CameraPose { yaw: 1.5, ..job(1).pose });
        let model = b.window.global::<CompareModel>();
        model.set_mode_index(1);
        model.set_renderer_index(1);

        follow();
        assert_eq!(session_id(), Some(first), "nothing moved");

        edit(&b);
        follow();
        let second = session_id().expect("a session");
        assert!(second > first);
        assert_labels(&b, "Baseline \"Start\"");
        let pose = with_live_on(Surface::Window, |live| live.pose()).and_then(|(_, pose)| pose);
        assert_eq!(pose.map(|pose| pose.yaw), Some(1.5));
        assert_eq!((model.get_mode_index(), model.get_renderer_index()), (1, 1));
        let now = design_id(&b);
        let described = with_live_on(Surface::Window, |live| {
            live.follow().map(|follow| follow.basis.describes(&now))
        });
        assert_eq!(described.and_then(|(_, described)| described), Some(true));
        assert_eq!(events.take().len(), 0, "following is no click");

        follow();
        assert_eq!(session_id(), Some(second));

        hold_baseline(1, "Second");
        follow();
        assert_ne!(session_id(), Some(second));
        assert_labels(&b, "Baseline \"Second\"");

        closes_when_it_cannot_follow(&b);
        release_all();
    });
}

/// The rest of the test above: a pair of a replaced document, a Baseline that is gone, a
/// session that follows nothing and no comparison setup at all.
fn closes_when_it_cannot_follow(b: &Bench) {
    let follow = || follow_design(&b.ui, &design_id(b));
    let pair = [
        VariantSide::open_design(),
        VariantSide::fixed(proposal(2), "Trial 3".to_owned()),
    ];
    open(&b.deps, Entry::Pair(Box::new(pair)));
    let replacement = EditorSession::with_history(proposal(3), History::new());
    b.deps
        .state
        .borrow_mut()
        .replace_wholesale(EditorState::fresh_from_session(replacement));
    follow();
    assert_closed(b);
    let gone = (
        "The comparison was closed: it belonged to the design that is no longer open.".to_owned(),
        "info".to_owned(),
    );
    assert_eq!(message(&b.ui), gone);

    follow();
    assert_eq!(message(&b.ui), gone);
    assert_eq!(session_id(), None);

    open(&b.deps, Entry::Baseline);
    callbacks::release_snapshot();
    follow();
    assert_closed(b);
    let refused = (
        format!("The comparison was closed. {NO_BASELINE}"),
        "warning".to_owned(),
    );
    assert_eq!(message(&b.ui), refused);

    show(
        Surface::Window,
        CompareOrigin::Snapshot,
        KeepGuard::ViewOnly,
        job(2),
    );
    let shown = session_id();
    follow();
    assert_eq!(session_id(), shown);
    assert_eq!(message(&b.ui), refused);

    release_all();
    follow();
    assert_eq!(session_id(), None);
}

#[test]
fn an_edit_and_a_new_baseline_reach_the_comparison() {
    on_ui_thread(|| {
        release_all();
        let b = bench(proposal(0));
        refuse_solves();
        hold_baseline(1, "Start");
        open(&b.deps, Entry::Baseline);
        let model = b.window.global::<CompareModel>();

        let before = session_id();
        edit(&b);
        design_moved::announce(&b.ui, &design_id(&b), false);
        assert_ne!(session_id(), before, "an edit");

        let before = session_id();
        baseline::set_baseline_to(&b.ui, &proposal(2), None, None, "Second");
        assert_ne!(session_id(), before, "Set as Baseline");
        assert_eq!(model.get_before_label(), "Baseline \"Second\"");

        let before = session_id();
        callbacks::hold_reference_snapshot(&b.ui, proposal(3), Vec::new(), "Lesson");
        assert_ne!(session_id(), before, "a lesson's original");
        assert_eq!(model.get_before_label(), "Baseline \"Lesson\"");
        assert_eq!(model.get_after_label(), "Current Design");

        close_window(true);
        baseline::set_baseline_to(&b.ui, &proposal(2), None, None, "Third");
        assert_closed(&b);
        release_all();
    });
}

#[test]
fn a_followed_window_settles_nothing_and_a_loaded_pair_raises_its_guide_event() {
    on_ui_thread(|| {
        release_all();
        let fixed = |number: u64, label: &str| VariantSide::fixed(proposal(number), label.to_owned());
        let entries = [
            Entry::Baseline,
            Entry::Retarget,
            Entry::Optimize(Reference::Current),
            Entry::Pair(Box::new([VariantSide::open_design(), fixed(1, "A")])),
            Entry::Pair(Box::new([fixed(1, "A"), fixed(2, "B")])),
        ];
        for entry in entries {
            assert_eq!(entry.settling(Opening::Follows), Settling::Nothing);
        }

        let b = bench(proposal(0));
        refuse_solves();
        let events = guide_events(&b.ui);
        open_landed(
            &b.deps,
            Entry::Pair(Box::new([fixed(1, "A"), fixed(2, "B")])),
        );
        let model = b.window.global::<CompareModel>();
        assert!(model.get_is_open());
        assert_eq!(model.get_before_label(), "A");
        assert_eq!(model.get_after_label(), "B");
        assert_eq!(events.take(), [SharedString::from(COMPARE_WINDOW_OPENED)]);
        release_all();
    });
}
