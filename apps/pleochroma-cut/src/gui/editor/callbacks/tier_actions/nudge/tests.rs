//! Tests of the nudge queue's identity and revision rules.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex},
};

use std::sync::atomic::Ordering;

use pleochroma_cut_core::TierId;
use pleochroma_editor::{
    guide::{lesson_start_spec, tier_position},
    session::{AngleStop, DRIVEN_ANGLE_HINT, tier_nudge_label},
};
use slint::{ComponentHandle, Timer};

use super::{
    EditVerdict, Nudge, NudgeKind, NudgeQueue, PendingNudges, STALE_NUDGE_MESSAGE, apply_batch,
    apply_nudge_intent, edit_verdict, expected_after, offset_tiers, resolve_nudge_targets,
};
use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            BUSY_EDIT_TEXT,
            callbacks::{
                TierEditPorts,
                test_window::{TestWindow, round_brilliant},
            },
            state::EditorState,
        },
        solid_preview::preview_state::{NullSink, SolidPreviewState},
    },
};

/// A nudge names tiers by identity, so after a reorder the same ids
/// resolve to their new rows, and an id whose tier is gone resolves to nothing (the whole nudge
/// is dropped).
#[test]
fn nudge_targets_follow_their_tier_ids_through_a_reorder() {
    let targets = [TierId(1), TierId(2)];
    let before = [TierId(3), TierId(1), TierId(2)];
    assert_eq!(resolve_nudge_targets(&before, &targets), Some(vec![1, 2]));
    let after = [TierId(2), TierId(3), TierId(1)];
    assert_eq!(resolve_nudge_targets(&after, &targets), Some(vec![2, 0]));
    let removed = [TierId(2), TierId(3)];
    assert_eq!(resolve_nudge_targets(&removed, &targets), None);
}

/// A batch queued at one revision (or epoch) is stale against any
/// other, which is what makes `NudgeQueue::drain` drop it and tell the cutter; the same pair
/// stays live. Without the check a bumped revision would apply the batch to a design it was not
/// made for.
#[test]
fn a_batch_is_live_only_at_the_epoch_and_revision_it_was_queued() {
    let mut batch = PendingNudges {
        epoch: 1,
        revision: 5,
        edits: Vec::new(),
    };
    batch.push(Nudge {
        targets: vec![TierId(1)],
        delta_deg: 0.5,
    });
    assert!(batch.is_live(1, 5));
    assert!(
        !batch.is_live(1, 6),
        "an undo, redo or edit moved the revision"
    );
    assert!(!batch.is_live(2, 5), "a new document moved the epoch");
}

/// A burst on the same targets sums into one nudge, a different target
/// set stays apart.
#[test]
fn a_burst_on_the_same_targets_sums_into_one_nudge() {
    let mut batch = PendingNudges {
        epoch: 0,
        revision: 0,
        edits: Vec::new(),
    };
    batch.push(Nudge {
        targets: vec![TierId(1)],
        delta_deg: 0.5,
    });
    batch.push(Nudge {
        targets: vec![TierId(1)],
        delta_deg: 0.25,
    });
    batch.push(Nudge {
        targets: vec![TierId(2)],
        delta_deg: 1.0,
    });
    assert_eq!(batch.edits.len(), 2);
    assert_eq!(batch.edits[0].delta_deg.to_bits(), 0.75f64.to_bits());
}

fn one_nudge(id: u64) -> Nudge {
    Nudge {
        targets: vec![TierId(id)],
        delta_deg: 1.0,
    }
}

/// The drain applies an edit on the rows its tiers hold now, and only
/// while the document is the one the batch was queued against and is at the revision the drain
/// expects.
#[test]
fn the_drain_applies_an_edit_only_at_the_expected_epoch_and_revision() {
    let live = [TierId(7), TierId(8)];
    assert_eq!(
        edit_verdict(3, 10, 3, 10, &live, &one_nudge(8)),
        EditVerdict::Apply(vec![1])
    );
}

/// A bumped revision (an undo, an edit of the cutter's own) stops the
/// drain and reports; nothing is applied.
#[test]
fn a_bumped_revision_stops_the_drain_and_is_reported() {
    let live = [TierId(7)];
    assert_eq!(
        edit_verdict(3, 10, 3, 11, &live, &one_nudge(7)),
        EditVerdict::Stale
    );
}

/// A new document (the epoch moved) in the middle of a batch stops the
/// drain and reports.
#[test]
fn a_bumped_epoch_mid_batch_stops_the_drain_and_is_reported() {
    let live = [TierId(7)];
    assert_eq!(
        edit_verdict(3, 10, 4, 10, &live, &one_nudge(7)),
        EditVerdict::Stale
    );
}

/// A tier that is gone skips its edit and is reported; the drain goes on
/// with the next edit.
#[test]
fn a_gone_tier_skips_its_edit_and_is_reported() {
    let live = [TierId(7)];
    assert_eq!(
        edit_verdict(3, 10, 3, 10, &live, &one_nudge(9)),
        EditVerdict::TierGone
    );
}

#[test]
fn a_revision_that_jumped_drops_the_rest_and_says_so() {
    assert_eq!(expected_after(10, 10), 10);
    assert_eq!(expected_after(10, 11), 11);
    assert_eq!(expected_after(10, 12), 11);
    assert_eq!(expected_after(10, 13), 11);
    assert_eq!(expected_after(u64::MAX, u64::MAX), u64::MAX);
    let live = [TierId(7)];
    assert_eq!(
        edit_verdict(3, expected_after(10, 13), 3, 13, &live, &one_nudge(7)),
        EditVerdict::Stale
    );
    assert_eq!(
        edit_verdict(3, expected_after(10, 11), 3, 11, &live, &one_nudge(7)),
        EditVerdict::Apply(vec![0])
    );
}

/// Runs a batch of nudges for the tiers 7, 8 and 9, queued at epoch 3 and revision 10, over a
/// design holding `live`. The call number `n` of the apply raises the revision by `raise[n]`, and
/// the first one also moves the epoch when `new_document` is set. Gives the applied rows and
/// whether a nudge was dropped.
fn run_batch(raise: [u64; 3], new_document: bool, live: &[u64]) -> (Vec<Vec<usize>>, bool) {
    let batch = PendingNudges {
        epoch: 3,
        revision: 10,
        edits: vec![one_nudge(7), one_nudge(8), one_nudge(9)],
    };
    let epoch = Cell::new(3);
    let revision = Cell::new(10);
    let mut applied = Vec::new();
    let dropped = apply_batch(
        batch,
        10,
        || {
            let ids = live.iter().copied().map(TierId).collect();
            (epoch.get(), revision.get(), ids)
        },
        |rows, _| {
            revision.set(revision.get() + raise[applied.len()]);
            if new_document {
                epoch.set(4);
            }
            applied.push(rows.to_vec());
        },
    );
    (applied, dropped)
}

#[test]
fn a_batch_that_meets_a_foreign_edit_is_told() {
    let all: &[u64] = &[7, 8, 9];
    let every_row = vec![vec![0], vec![1], vec![2]];
    assert_eq!(
        run_batch([1, 1, 1], false, all),
        (every_row.clone(), false)
    );
    assert_eq!(run_batch([3, 1, 1], false, all), (vec![vec![0]], true));
    assert_eq!(run_batch([1, 0, 1], false, all), (every_row, false));
    assert_eq!(run_batch([1, 1, 1], true, all), (vec![vec![0]], true));
    assert_eq!(
        run_batch([1, 1, 1], false, &[7, 9]),
        (vec![vec![0], vec![1]], true)
    );
}

#[test]
fn three_nudges_of_one_batch_all_land() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let w = TestWindow::on(round_brilliant());
        let queue = Rc::new(NudgeQueue {
            ui: w.ui.as_weak(),
            ports: TierEditPorts::new(
                &w.state,
                &w.render_ctx,
                &w.preview_state,
                &w.solid_last_solved,
            ),
            pending: RefCell::new(None),
            timer: Timer::default(),
        });
        // A batch of 0.5 for the rows 0, 1 and 2, queued `behind` revisions ago.
        let post = |behind: u64| {
            let st = w.state.borrow();
            let edits = (0..3)
                .map(|row| Nudge {
                    targets: vec![st.design.tier_ids[row]],
                    delta_deg: 0.5,
                })
                .collect();
            *queue.pending.borrow_mut() = Some(PendingNudges {
                epoch: st.design_epoch.load(Ordering::Relaxed),
                revision: st.current_generation() - behind,
                edits,
            });
        };
        let shown = || -> Vec<f64> {
            let st = w.state.borrow();
            st.design.tiers[..3]
                .iter()
                .map(|tier| tier.angle_deg.abs())
                .collect()
        };

        let before = shown();
        post(0);
        assert!(queue.drain());
        let after = shown();
        for (old, new) in before.iter().zip(&after) {
            assert!((new - old - 0.5).abs() < 1e-9, "{old} became {new}");
        }
        assert_eq!(w.message().0, "");

        post(1);
        assert!(queue.drain());
        assert_eq!(shown(), after);
        assert_eq!(
            w.message(),
            (STALE_NUDGE_MESSAGE.to_owned(), "info".to_owned())
        );

        post(0);
        let held = w.state.borrow_mut();
        assert!(!queue.drain());
        assert!(queue.pending.borrow().is_some());
        drop(held);
        assert!(queue.drain());
        assert!(queue.drain(), "nothing is queued");
    });
}

/// The edit handles around `state`.
fn ports_on(state: EditorState) -> TierEditPorts {
    TierEditPorts::new(
        &Rc::new(RefCell::new(state)),
        &Arc::new(Mutex::new(RenderContext::default())),
        &SolidPreviewState::new(Arc::new(NullSink)),
        &Arc::new(Mutex::new(None)),
    )
}

/// A queue of its own: a window that is already gone, a state of its own.
fn queue_with(pending: Option<PendingNudges>) -> Rc<NudgeQueue> {
    Rc::new(NudgeQueue {
        ui: slint::Weak::default(),
        ports: ports_on(EditorState::fresh()),
        pending: RefCell::new(pending),
        timer: Timer::default(),
    })
}

/// The round brilliant.
fn brilliant() -> TierEditPorts {
    ports_on(
        EditorState::fresh_from_template(lesson_start_spec(1), 1).expect("the round brilliant"),
    )
}

fn row(ports: &TierEditPorts, name: &str) -> usize {
    tier_position(&ports.state.borrow().design, name).expect(name)
}

/// The girdle breaks follow their mains by a relation.
fn drive_the_breaks(ports: &TierEditPorts) {
    let upper = row(ports, "Upper Girdle");
    let lower = row(ports, "Lower Girdle");
    let mut st = ports.state.borrow_mut();
    st.set_tier_relation(upper, "[Crown Main] + 6.5")
        .expect("a relation");
    st.set_tier_relation(lower, "[Pavilion Main] + 1.5")
        .expect("a relation");
}

/// Offsets `rows` by `degrees` and returns the answer and the message on screen.
fn typed(ui: &MainWindow, ports: &TierEditPorts, rows: &[usize], degrees: f64) -> (bool, String) {
    crate::gui::messages::dismiss_test_window(ui);
    let moved = apply_nudge_intent(ui, ports, rows, degrees, NudgeKind::Typed);
    (moved, ui.get_toast_message().to_string())
}

#[test]
fn an_offset_that_moves_nothing_answers_no() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");

        let ports = brilliant();
        drive_the_breaks(&ports);
        let driven = [row(&ports, "Upper Girdle"), row(&ports, "Lower Girdle")];
        assert_eq!(
            typed(&ui, &ports, &driven, 0.5),
            (false, DRIVEN_ANGLE_HINT.to_string())
        );
        let mixed = [row(&ports, "Crown Main"), driven[0]];
        assert_eq!(
            typed(&ui, &ports, &mixed, 0.5),
            (true, DRIVEN_ANGLE_HINT.to_string())
        );

        let ports = brilliant();
        let flat = [row(&ports, "Culet"), row(&ports, "Table")];
        let labels = flat
            .map(|index| tier_nudge_label(&ports.state.borrow().design, index))
            .join(", ");
        assert_eq!(
            typed(&ui, &ports, &flat, -1.0),
            (false, AngleStop::Zero.message(&labels))
        );

        let ports = brilliant();
        let crown = row(&ports, "Crown Main");
        let upper = row(&ports, "Upper Girdle");
        ports
            .state
            .borrow_mut()
            .set_tier_relation(upper, "[Crown Main] + 50")
            .expect("a relation");
        let refusal = ports
            .state
            .borrow_mut()
            .offset_displayed_angles(&[crown], 10.0)
            .expect_err("the follower would pass 90 degrees")
            .to_string();
        assert_eq!(typed(&ui, &ports, &[crown], 10.0), (false, refusal));

        let ports = brilliant();
        let pair = [row(&ports, "Crown Main"), row(&ports, "Pavilion Main")];
        let held = ports.state.borrow_mut();
        assert_eq!(
            typed(&ui, &ports, &pair, 0.5),
            (false, BUSY_EDIT_TEXT.to_string())
        );
        drop(held);
        assert_eq!(typed(&ui, &ports, &pair, 0.5), (true, String::new()));

        crate::gui::messages::dismiss_test_window(&ui);
        assert!(!offset_tiers(&ui, &ports, &pair, 0.0));
        assert_eq!(
            ui.get_toast_message().as_str(),
            "Offset 0 changes nothing. Type another number."
        );
    });
}

#[test]
fn the_wheel_still_merges() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ports = brilliant();
        let pair = [row(&ports, "Crown Main"), row(&ports, "Pavilion Main")];
        for _ in 0..2 {
            assert!(apply_nudge_intent(
                &ui,
                &ports,
                &pair,
                0.5,
                NudgeKind::Wheel
            ));
        }
        assert_eq!(ports.state.borrow().history_position(), 1);

        let batch = {
            let st = ports.state.borrow();
            PendingNudges {
                epoch: st.design_epoch.load(Ordering::Relaxed),
                revision: st.current_generation(),
                edits: vec![Nudge {
                    targets: vec![st.design.tier_ids[2]],
                    delta_deg: 1.0,
                }],
            }
        };
        let queue = Rc::new(NudgeQueue {
            ui: ui.as_weak(),
            ports: ports.clone(),
            pending: RefCell::new(Some(batch)),
            timer: Timer::default(),
        });
        assert!(queue.drain());
        assert!(queue.pending.borrow().is_none());
        assert_eq!(ports.state.borrow().history_position(), 2);
    });
}

/// Every answer of `commit_tier_angle`, and the messages of the old callback.
#[test]
fn an_angle_is_committed_by_identity_and_answers_why_not() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let w = crate::gui::editor::callbacks::tier_actions::settle::tests::wired();
        let model = w.ui.global::<crate::EditorModel>();
        let id = |r: usize| w.state.borrow().tier_form_identity(r);
        let commit = |identity: &str, text: &str| {
            model
                .invoke_commit_tier_angle(identity.into(), text.into())
                .to_string()
        };
        let angle = |r: usize| w.state.borrow().design.tiers[r].angle_deg.to_bits();
        let undo = || w.state.borrow().history().len_undo();
        let too_steep = "Angle 95.00\u{b0} exceeds 90\u{b0} -- angles are measured from the \
                         girdle plane, so no crown or pavilion facet can be steeper than that.";

        assert_eq!(commit(&id(2), "35.25"), "");
        assert_eq!(angle(2), 35.25_f64.to_bits());
        assert_eq!(undo(), 1);
        assert_eq!(commit(&id(2), "35.25"), "");
        assert_eq!(undo(), 1);
        assert_eq!(commit(&id(5), "42"), "");
        assert_eq!(angle(5), (-42.0_f64).to_bits());
        let before = w.state.borrow().design.clone();
        assert_eq!(commit(&id(2), "95"), too_steep);
        assert_eq!(commit("0:flat:99", "30"), super::TIER_GONE_TEXT);
        assert_eq!(commit("", "30"), super::TIER_GONE_TEXT);
        let held_id = id(2);
        let held = w.state.borrow_mut();
        assert_eq!(commit(&held_id, "36"), BUSY_EDIT_TEXT);
        drop(held);
        model.on_flush_pending_nudges(|| true);
        assert_eq!(commit(&id(2), "36"), BUSY_EDIT_TEXT);
        assert_eq!(w.state.borrow().design, before);
        assert_eq!(w.message().0, "", "the commit shows no message");
        model.on_flush_pending_nudges(|| false);

        let inline = |index: i32, text: &str| {
            crate::gui::messages::dismiss_test_window(&w.ui);
            model.invoke_inline_set_angle(index, text.into());
            w.message()
        };
        assert_eq!(inline(2, "35.25"), ("No change.".to_owned(), "info".to_owned()));
        assert_eq!(inline(2, "95"), (too_steep.to_owned(), "error".to_owned()));
        assert_eq!(inline(-1, "30").0, "");
        assert_eq!(inline(99, "30").0, "");
        assert_eq!(inline(2, "36").0, "");
        assert_eq!(angle(2), 36.0_f64.to_bits());
    });
}

/// `ACTIVE_NUDGES`: each window's handlers own their queue, so draining one window's queue
/// leaves the other's batch where it is. (Two handler sets stand for two windows: the queue is
/// reached only through the closure that owns it.)
#[test]
fn two_windows_flush_only_their_own_queue() {
    let batch = || PendingNudges {
        epoch: 0,
        revision: 0,
        edits: vec![one_nudge(1)],
    };
    let first = queue_with(Some(batch()));
    let second = queue_with(Some(batch()));
    assert!(first.drain(), "the first window's queue settles");
    assert!(first.pending.borrow().is_none());
    assert!(
        second.pending.borrow().is_some(),
        "the second window's batch is still waiting for its own flush"
    );
    assert!(second.drain());
    assert!(second.pending.borrow().is_none());
}
