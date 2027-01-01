//! The History tab's glue: when the rows are out of date, how they are rebuilt, and how a
//! row's picture is asked for.
//!
//! The wording, cache keys, drawing and thread have their own tests; the Slint side is not run
//! here.

mod outline_and_words;

use super::rows::Detail;
use super::*;
use crate::{
    GuideAllow, GuideStepData, gui::solid_preview::preview_state::NullSink,
};
use pleochroma_cut_core::{Edit, History};
use pleochroma_cut_ui_units::on_ui_thread;
use std::time::Instant;

/// A state whose history holds `steps` preform-offset changes.
fn state_with_steps(steps: usize) -> EditorState {
    let mut state = EditorState::fresh();
    for step in 0..steps {
        state
            .apply(Edit::SetPreformYOffset {
                y_offset: 0.05f64.mul_add(step as f64, 0.1),
            })
            .expect("edit must apply");
    }
    state
}

fn new_panel() -> (Panel, Rc<VecModel<HistoryRowData>>) {
    let model = Rc::new(VecModel::<HistoryRowData>::default());
    (Panel::new(Rc::clone(&model)), model)
}

fn titles(model: &VecModel<HistoryRowData>) -> Vec<String> {
    model.iter().map(|row| row.title.to_string()).collect()
}

fn view(position: usize, title: &str) -> RowView<'_> {
    RowView {
        position,
        title,
        detail: if position == 0 {
            Detail::Start
        } else {
            Detail::Step(position)
        },
        current: false,
    }
}

/// The second line of the "Start" row, the last one of the list.
fn start_line(model: &VecModel<HistoryRowData>) -> String {
    model
        .row_data(model.row_count() - 1)
        .expect("the Start row")
        .detail
        .to_string()
}

/// One change of the design that is not one of `state_with_steps`.
fn change(state: &mut EditorState, y_offset: f64) {
    state
        .apply(Edit::SetPreformYOffset { y_offset })
        .expect("edit must apply");
}

#[test]
fn a_dropped_step_moves_start_and_keeps_every_other_picture() {
    let mut state = state_with_steps(History::MAX_UNDO_STEPS);
    let (mut panel, model) = new_panel();
    assert!(panel.sync(&state, 72));
    let mut cache = ThumbCache::<usize>::new(2000);
    for (position, design) in panel.designs.iter().enumerate() {
        let key = ThumbKey {
            design: design.clone(),
            edge_px: 72,
        };
        cache.store_ready(key, position);
    }
    assert_eq!(state.history_position(), History::MAX_UNDO_STEPS);

    change(&mut state, 77.0);
    assert!(panel.sync(&state, 72));
    assert_eq!(state.history_position(), History::MAX_UNDO_STEPS);
    for (position, design) in panel.designs.iter().enumerate() {
        let key = ThumbKey {
            design: design.clone(),
            edge_px: 72,
        };
        let expected = if position < History::MAX_UNDO_STEPS {
            Lookup::Ready(position + 1)
        } else {
            Lookup::Requested
        };
        assert_eq!(cache.lookup(&key), expected, "position {position}");
    }
    let last = model
        .row_data(model.row_count() - 1)
        .expect("the Start row");
    assert_eq!(last.title.as_str(), "Start");
    assert_eq!(
        last.detail.as_str(),
        "The oldest design the history still keeps"
    );
    assert!(last.start);
}

#[test]
fn start_keeps_its_sentence_until_a_step_drops_out() {
    const KEPT: &str = "The design as it was opened or created";
    for steps in [0, 1] {
        let (mut panel, model) = new_panel();
        assert!(panel.sync(&state_with_steps(steps), 72));
        assert_eq!(start_line(&model), KEPT, "{steps} steps");
    }
    let mut state = state_with_steps(History::MAX_UNDO_STEPS);
    let (mut panel, model) = new_panel();
    assert!(panel.sync(&state, 72));
    assert_eq!(start_line(&model), KEPT);
    change(&mut state, 77.0);
    assert!(panel.sync(&state, 72));
    assert_eq!(
        start_line(&model),
        "The oldest design the history still keeps"
    );
}

#[test]
fn a_picture_is_drawn_again_when_the_design_changes_but_not_when_it_is_undone() {
    let mut state = state_with_steps(2);
    let (mut panel, _model) = new_panel();
    assert!(panel.sync(&state, 72));
    let kept = panel.designs.clone();

    state.undo().expect("undo must work");
    assert!(panel.sync(&state, 72));
    assert_eq!(panel.designs, kept);
    state.redo().expect("redo must work");
    assert!(panel.sync(&state, 72));
    assert_eq!(panel.designs, kept);

    state
        .session
        .apply_coalescing(
            Edit::SetPreformYOffset { y_offset: 5.0 },
            9,
            Duration::ZERO,
        )
        .expect("edit must apply");
    assert!(panel.sync(&state, 72));
    let before = panel.designs.clone();
    state
        .session
        .apply_coalescing(
            Edit::SetPreformYOffset { y_offset: 6.0 },
            9,
            Duration::from_millis(100),
        )
        .expect("edit must apply");
    assert!(panel.sync(&state, 72));
    assert_eq!(panel.designs.len(), before.len());
    let older = before.len() - 1;
    assert_eq!(panel.designs[..older], before[..older]);
    assert_ne!(panel.designs[older], before[older]);

    let designs = panel.designs.clone();
    assert!(panel.sync(&state, 144));
    assert_eq!(panel.designs, designs);
    assert_eq!(panel.edge_px, 144);
}

/// A click on row `row` of a list of `steps` steps, with `change` made after it was drawn.
struct Click {
    steps: usize,
    row: usize,
    change: fn(&mut EditorState),
    lands: Option<usize>,
}

fn untouched(_state: &mut EditorState) {}

fn one_more(state: &mut EditorState) {
    change(state, 77.0);
}

fn two_more(state: &mut EditorState) {
    change(state, 77.0);
    change(state, 78.0);
}

fn back_and_edit(state: &mut EditorState) {
    state.jump_to(1).expect("jump must work");
    change(state, 79.0);
}

fn replaced(state: &mut EditorState) {
    *state = EditorState::fresh();
}

#[test]
fn a_click_goes_to_the_design_of_the_row() {
    let click = |steps, row, change: fn(&mut EditorState), lands| Click {
        steps,
        row,
        change,
        lands,
    };
    let full = History::MAX_UNDO_STEPS;
    for (case, click) in [
        click(3, 2, untouched, Some(2)),
        click(3, 2, one_more, Some(2)),
        click(full, 0, two_more, None),
        click(full, 1, one_more, Some(0)),
        click(3, 3, back_and_edit, None),
        click(3, 1, back_and_edit, Some(1)),
        click(3, 2, replaced, None),
        click(3, 4, untouched, None),
    ]
    .into_iter()
    .enumerate()
    {
        let mut state = state_with_steps(click.steps);
        let (mut panel, _model) = new_panel();
        assert!(panel.sync(&state, 72));
        let clicked = panel.design_at(click.row);
        (click.change)(&mut state);
        assert_eq!(
            clicked_position(clicked.as_ref(), &state),
            click.lands,
            "case {case}"
        );
    }
}

#[test]
fn a_click_that_leads_nowhere_changes_nothing_and_says_so() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        crate::gui::messages::install(&ui);
        let state = Rc::new(RefCell::new(state_with_steps(2)));
        setup_history_panel(
            &ui,
            &state,
            &Arc::new(Mutex::new(RenderContext::default())),
            &SolidPreviewState::new(Arc::new(NullSink)),
            &Arc::new(Mutex::new(None)),
        );
        let history = ui.global::<HistoryModel>();
        let guide = ui.global::<GuideModel>();
        let step = GuideStepData {
            allow: GuideAllow {
                history: false,
                ..GuideAllow::default()
            },
            ..GuideStepData::default()
        };
        guide.set_steps(ModelRc::new(VecModel::from(vec![step])));

        guide.set_open(true);
        history.invoke_jump(1);
        assert_eq!(ui.get_toast_message(), "", "the history is locked");
        assert_eq!(state.borrow().history_position(), 2);

        guide.set_open(false);
        history.invoke_jump(-1);
        assert_eq!(ui.get_toast_message(), "", "no such row");
        assert_eq!(state.borrow().history_position(), 2);

        history.invoke_jump(1);
        assert_eq!(
            ui.get_toast_message(),
            "The history changed. Choose the step again."
        );
        assert_eq!(
            ui.global::<crate::MessageModel>().get_kind(),
            "info"
        );
        assert_eq!(state.borrow().history_position(), 2);
    });
}

#[test]
fn counts_saturate_into_slints_int() {
    assert_eq!(to_i32(0), 0);
    assert_eq!(to_i32(7), 7);
    assert_eq!(to_i32(usize::MAX), i32::MAX);
}

#[test]
fn a_row_is_written_when_any_of_its_fields_differs() {
    let shown = RowView {
        position: 3,
        title: "Set P1 angle",
        detail: Detail::Step(3),
        current: true,
    };
    let row = to_row_data(&shown);
    assert_eq!(row.position, 3);
    assert_eq!(row.title.as_str(), "Set P1 angle");
    assert_eq!(row.detail.as_str(), "Step 3");
    assert!(row.current && !row.undone && !row.start);
    assert!(shows(&row, &shown));
    for changed in [
        RowView {
            position: 4,
            detail: Detail::Step(4),
            ..shown
        },
        RowView {
            title: "Set P1 angles",
            ..shown
        },
        RowView {
            current: false,
            ..shown
        },
        RowView {
            detail: Detail::Undone(3),
            ..shown
        },
    ] {
        assert!(!shows(&row, &changed), "{changed:?}");
    }

    let start = view(0, "Start");
    let row = to_row_data(&start);
    assert!(row.start && shows(&row, &start));
    let oldest = RowView {
        detail: Detail::OldestKept,
        ..start
    };
    assert!(!shows(&row, &oldest));
}

#[test]
fn the_waiting_picture_is_marked_as_still_drawing() {
    assert!(waiting_thumb().waiting);
    assert_eq!(waiting_thumb().text.as_str(), "Drawing");
}

#[test]
fn the_signature_is_stable_while_nothing_changes() {
    let state = state_with_steps(2);
    assert_eq!(Signature::of(&state, 72), Signature::of(&state, 72));
}

#[test]
fn every_kind_of_history_change_moves_the_signature() {
    let mut state = state_with_steps(2);
    let mut seen = vec![Signature::of(&state, 72)];
    let mut expect_new = |state: &EditorState, what: &str| {
        let now = Signature::of(state, 72);
        assert!(!seen.contains(&now), "{what} left the signature as it was");
        seen.push(now);
    };

    state.undo().expect("undo must work");
    expect_new(&state, "an undo");
    state.redo().expect("redo must work");
    expect_new(&state, "a redo");
    state
        .apply(Edit::SetPreformYOffset { y_offset: 0.9 })
        .expect("edit must apply");
    expect_new(&state, "a new edit");
    state.jump_to(0).expect("jump must work");
    expect_new(&state, "a jump");
    state.design_epoch.fetch_add(1, Ordering::Relaxed);
    expect_new(&state, "a new design");
}

#[test]
fn the_picture_size_moves_the_signature() {
    let state = state_with_steps(1);
    assert_ne!(Signature::of(&state, 72), Signature::of(&state, 144));
}

#[test]
fn rows_grow_change_and_shrink_in_place() {
    let (panel, model) = new_panel();

    let written = panel.push_rows(&[view(2, "Two"), view(1, "One"), view(0, "Start")]);
    assert_eq!(titles(&model), ["Two", "One", "Start"]);
    assert_eq!(written, 3);

    // A new step on top is inserted; the rows below keep their place.
    let grown = [
        view(3, "Three"),
        view(2, "Two"),
        view(1, "One"),
        view(0, "Start"),
    ];
    assert_eq!(panel.push_rows(&grown), 1);
    assert_eq!(titles(&model), ["Three", "Two", "One", "Start"]);

    // One row's wording changes (a nudge merged into the newest step).
    let reworded = [
        view(3, "Three, further"),
        view(2, "Two"),
        view(1, "One"),
        view(0, "Start"),
    ];
    assert_eq!(panel.push_rows(&reworded), 1);
    assert_eq!(titles(&model), ["Three, further", "Two", "One", "Start"]);

    // A new design: fewer rows than before.
    assert_eq!(panel.push_rows(&[view(0, "Start")]), 0);
    assert_eq!(titles(&model), ["Start"]);

    assert_eq!(panel.push_rows(&[]), 0);
    assert_eq!(model.row_count(), 0);

    // Two rows go at the top.
    let marked = RowView {
        current: true,
        ..view(1, "One")
    };
    let four = [view(3, "Three"), view(2, "Two"), marked, view(0, "Start")];
    assert_eq!(panel.push_rows(&four), 4);
    assert_eq!(panel.push_rows(&[marked, view(0, "Start")]), 0);
    assert_eq!(titles(&model), ["One", "Start"]);

    // A row below the top differs while one is inserted: both are written.
    let three = [view(2, "Two"), view(1, "One"), view(0, "Start")];
    assert_eq!(panel.push_rows(&three), 2);
    assert_eq!(titles(&model), ["Two", "One", "Start"]);
}

#[test]
fn a_merged_nudge_writes_one_row_and_a_new_step_two() {
    let mut state = state_with_steps(300);
    let (panel, model) = new_panel();
    let push = |state: &EditorState| {
        let entries = state.history_entries_ref();
        let rows = super::rows::build_rows(&entries, state.history_position(), false);
        panel.push_rows(&rows)
    };
    let nudge = |state: &mut EditorState, y_offset: f64, now: Duration| {
        state
            .session
            .apply_coalescing(Edit::SetPreformYOffset { y_offset }, 9, now)
            .expect("edit must apply");
    };

    assert_eq!(push(&state), 301);
    assert_eq!(model.row_count(), 301);
    assert_eq!(push(&state), 0);
    assert_eq!(model.row_count(), 301);
    nudge(&mut state, 5.0, Duration::ZERO);
    assert_eq!(push(&state), 2);
    assert_eq!(model.row_count(), 302);
    nudge(&mut state, 6.0, Duration::from_millis(100));
    assert_eq!(push(&state), 1);
    assert_eq!(model.row_count(), 302);
    state.undo().expect("undo must work");
    assert_eq!(push(&state), 2);
    assert_eq!(model.row_count(), 302);
}

#[test]
fn a_sync_lists_the_steps_newest_first_and_ends_with_start() {
    let state = state_with_steps(2);
    let (mut panel, model) = new_panel();

    assert!(panel.sync(&state, 72), "the first look must build the rows");
    let rows: Vec<HistoryRowData> = model.iter().collect();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows.iter().map(|row| row.position).collect::<Vec<_>>(),
        [2, 1, 0]
    );
    assert!(rows[0].current && !rows[1].current && !rows[2].current);
    assert!(rows[2].start);
    assert_eq!(panel.current_position, 2);
    assert_eq!(panel.step_count, 2);
    assert_eq!(panel.designs, state.history_identities());
    assert_eq!(panel.edge_px, 72);
}

#[test]
fn a_second_look_at_an_unchanged_history_does_nothing() {
    let state = state_with_steps(1);
    let (mut panel, _model) = new_panel();
    assert!(panel.sync(&state, 72));
    let version = panel.version;
    assert!(!panel.sync(&state, 72));
    assert_eq!(
        panel.version, version,
        "pictures must not be asked for again"
    );
}

#[test]
fn undone_steps_stay_listed_and_are_marked() {
    let mut state = state_with_steps(3);
    let (mut panel, model) = new_panel();
    assert!(panel.sync(&state, 72));

    state.jump_to(1).expect("jump must work");
    assert!(panel.sync(&state, 72), "a jump must show");
    let rows: Vec<HistoryRowData> = model.iter().collect();
    assert_eq!(rows.len(), 4);
    assert_eq!(
        rows.iter().map(|row| row.undone).collect::<Vec<_>>(),
        [true, true, false, false]
    );
    assert!(rows[2].current, "step 1 is where the design stands");
    assert_eq!(panel.current_position, 1);
    assert_eq!(panel.step_count, 3, "undone steps still count");
}

#[test]
fn a_new_edit_after_a_jump_back_drops_the_undone_rows() {
    let mut state = state_with_steps(3);
    let (mut panel, model) = new_panel();
    state.jump_to(1).expect("jump must work");
    state
        .apply(Edit::SetPreformYOffset { y_offset: 0.9 })
        .expect("edit must apply");

    assert!(panel.sync(&state, 72));
    assert_eq!(model.row_count(), 3);
    assert!(model.iter().all(|row| !row.undone));
}

#[test]
fn a_row_without_a_known_step_shows_the_waiting_picture() {
    let state = state_with_steps(1);
    let (mut panel, _model) = new_panel();

    // Nothing built yet, so no step has a key.
    assert!(panel.thumbnail(1).waiting);
    assert!(panel.sync(&state, 72));
    assert!(panel.thumbnail(-1).waiting);
    assert!(panel.thumbnail(99).waiting);
}

#[test]
fn asking_twice_for_the_same_picture_queues_it_once() {
    let state = state_with_steps(1);
    let (mut panel, _model) = new_panel();
    assert!(panel.sync(&state, 72));
    let key = ThumbKey {
        design: panel.designs[1].clone(),
        edge_px: 72,
    };

    assert!(panel.thumbnail(1).waiting);
    assert!(matches!(panel.cache.lookup(&key), Lookup::Waiting));
    assert!(panel.thumbnail(1).waiting);
}

#[test]
fn a_requested_picture_comes_back_from_the_thread() {
    let state = state_with_steps(1);
    let (mut panel, _model) = new_panel();
    assert!(panel.sync(&state, 72));
    assert!(panel.thumbnail(1).waiting);

    // A fresh design shows its rough, so the answer is a picture.
    wait_for_pictures(&mut panel);
    let thumb = panel.thumbnail(1);
    assert!(!thumb.waiting, "the thread never answered");
    assert_eq!(thumb.text.as_str(), "");
    let size = thumb.picture.size();
    assert_eq!((size.width, size.height), (72, 72));
}

/// Takes in what the thread finishes, waiting at most 20 seconds for it.
fn wait_for_pictures(panel: &mut Panel) {
    let started = Instant::now();
    while !panel.collect_finished() && started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_refused_drawing_thread_answers_the_row_and_the_next_request_starts_it() {
    let fault = crate::harness_support::refuse_next_thread("history-thumbnails");
    let state = state_with_steps(1);
    let (mut panel, _model) = new_panel();
    assert!(panel.sync(&state, 72));

    let refused = panel.thumbnail(1);
    assert_eq!(refused.text.as_str(), "No Picture");
    assert!(!refused.waiting);
    assert!(fault.reached());
    assert!(panel.refused);

    let again = panel.thumbnail(1);
    assert_eq!(again.text.as_str(), "No Picture");
    assert!(!again.waiting);
    assert_eq!(panel.worker.queued(), 0);

    let other = panel.thumbnail(0);
    assert_eq!(other.text.as_str(), "Drawing");
    assert!(other.waiting);
    assert!(!panel.refused);

    wait_for_pictures(&mut panel);
    let start = panel.thumbnail(0);
    assert_eq!(start.text.as_str(), "");
    assert!(start.picture.size().width > 0);

    assert_eq!(panel.thumbnail(1).text.as_str(), "Drawing");
    wait_for_pictures(&mut panel);
    let step = panel.thumbnail(1);
    assert_eq!(step.text.as_str(), "");
    assert!(step.picture.size().width > 0);
}

#[test]
fn opening_the_tab_again_tries_the_refused_pictures_again() {
    let (mut panel, _model) = new_panel();
    let version = panel.version;
    panel.retry_unstarted();
    assert_eq!(panel.version, version);

    let fault = crate::harness_support::refuse_next_thread("history-thumbnails");
    assert!(panel.sync(&state_with_steps(1), 72));
    assert_eq!(panel.thumbnail(1).text.as_str(), "No Picture");
    assert!(fault.reached());
    let version = panel.version;
    panel.retry_unstarted();
    assert_eq!(panel.version, version + 1);
    assert!(!panel.refused);
    assert_eq!(panel.thumbnail(1).text.as_str(), "Drawing");
}

#[test]
fn finished_pictures_bump_the_version_the_rows_watch() {
    let state = state_with_steps(1);
    let (mut panel, _model) = new_panel();
    assert!(panel.sync(&state, 72));
    let version = panel.version;
    assert!(!panel.collect_finished(), "nothing was asked for yet");
    assert_eq!(panel.version, version);

    assert!(panel.thumbnail(0).waiting);
    wait_for_pictures(&mut panel);
    assert_ne!(panel.version, version, "the rows would never ask again");
}
