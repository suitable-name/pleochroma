//! The handlers of `TypedDrafts` over the owner of the tier table's angle.

use std::{cell::Cell, rc::Rc};

use pleochroma_cut_core::Edit;
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use slint::{ComponentHandle, SharedString};

use super::{FORM_CONFLICT_TEXT, Settling, owners::owner_of, setup_typed_drafts};
use crate::{
    EditorModel, MainWindow, TierDraft, TypedDrafts,
    gui::editor::{
        callbacks::{
            test_window::TestWindow,
            tier_actions::settle::tests::{load, wired},
        },
        view::refresh_editor_panel_stale,
    },
};

const GONE: &str = "The tier is gone, so the text typed for it was dropped.";

fn draft_of(w: &TestWindow, row: usize) -> String {
    format!("tier-angle:{}", w.state.borrow().tier_form_identity(row))
}

fn angle(w: &TestWindow, row: usize) -> u64 {
    w.state.borrow().design.tiers[row].angle_deg.to_bits()
}

fn undo_steps(w: &TestWindow) -> usize {
    w.state.borrow().history().len_undo()
}

/// The message on screen, taken down.
fn take_message(w: &TestWindow) -> (String, String) {
    let message = w.message();
    crate::gui::messages::dismiss_test_window(&w.ui);
    message
}

#[test]
fn a_typed_draft_reaches_the_design_once_and_a_bad_one_is_told_once() {
    on_ui_thread(|| {
        let w = wired();
        let a = draft_of(&w, 2);
        let drafts = w.ui.global::<TypedDrafts>();
        let id = slint::SharedString::from(a.as_str());
        let stage = |text: &str, saved: &str| {
            drafts.invoke_stage(id.clone(), text.into(), saved.into());
        };
        let text = |saved: &str| drafts.invoke_text(id.clone(), saved.into(), 0).to_string();
        let problem = || drafts.invoke_problem(id.clone(), 0).to_string();
        // Runs `call` and says whether it counted `revision` up.
        let grows = |call: &dyn Fn()| {
            let before = drafts.get_revision();
            call();
            drafts.get_revision() > before
        };

        assert!(!grows(&|| drafts.invoke_stage(
            "nobody:1".into(),
            "x".into(),
            "".into()
        )));
        assert_eq!(drafts.invoke_text("nobody:1".into(), "".into(), 0), "");

        assert!(grows(&|| stage("35.25", "34.5")));
        assert!(grows(&|| assert_eq!(drafts.invoke_settle(), 0)));
        assert_eq!(angle(&w, 2), 35.25_f64.to_bits());
        assert_eq!(undo_steps(&w), 1);
        assert!(!grows(&|| assert_eq!(drafts.invoke_settle(), 0)));
        assert_eq!(undo_steps(&w), 1);

        assert!(grows(&|| stage("95", "35.25")));
        take_message(&w);
        assert!(grows(&|| assert!(!drafts.invoke_commit(id.clone(), false))));
        assert!(problem().contains("exceeds 90"));
        assert_eq!(text("35.25"), "95");
        assert_eq!(take_message(&w).1, "error");
        assert!(!grows(&|| assert!(!drafts.invoke_commit(id.clone(), false))));
        assert_eq!(take_message(&w).0, "");
        assert!(!grows(&|| assert!(!drafts.invoke_commit(id.clone(), true))));
        assert!(take_message(&w).0.contains("exceeds 90"));
        assert_eq!(drafts.invoke_settle(), 2);
        take_message(&w);

        assert!(grows(&|| drafts.invoke_discard(id.clone())));
        assert_eq!(text("35.25"), "35.25");
        assert_eq!(problem(), "");

        let missing = slint::SharedString::from("tier-angle:0:flat:99");
        assert!(grows(&|| drafts.invoke_stage(
            missing.clone(),
            "36".into(),
            "".into()
        )));
        assert!(grows(&|| assert!(drafts.invoke_commit(missing.clone(), true))));
        assert_eq!(take_message(&w), (GONE.to_owned(), "warning".to_owned()));

        stage("39", "35.25");
        assert!(grows(&|| drafts.invoke_follow(id.clone(), "40".into())));
        assert_eq!(text("40"), "40");

        // Enter on a good text applies it; Enter again finds nothing.
        stage("36", "35.25");
        assert!(grows(&|| assert!(drafts.invoke_commit(id.clone(), true))));
        assert_eq!(angle(&w, 2), 36.0_f64.to_bits());
        assert_eq!(undo_steps(&w), 2);
        assert!(!grows(&|| assert!(drafts.invoke_commit(id.clone(), true))));
        assert_eq!(take_message(&w).0, "");

        // An id splits at its first `:`; an identity holds more.
        let parts = |id| owner_of(id).map(|(owner, key)| (owner.kind, key));
        assert_eq!(parts("tier-angle:0:flat:2"), Some(("tier-angle", "0:flat:2")));
        assert_eq!(parts("tier-angle"), Some(("tier-angle", "")));
        assert_eq!(parts("nobody:1"), None);
    });
}

#[test]
fn settling_never_starts_inside_itself_and_a_removed_field_does_not_nag() {
    // A second step cannot start while one holds the guard.
    let flag = Cell::new(false);
    let running = Settling::enter(&flag);
    assert!(running.is_some());
    assert!(Settling::enter(&flag).is_none());
    assert!(flag.get(), "a refused entry leaves the guard on");
    drop(running);
    assert!(Settling::enter(&flag).is_some());

    on_ui_thread(|| {
        // The commit of a draft asks for the step again: it answers done and runs nothing.
        let w = wired();
        let a = draft_of(&w, 2);
        let inner = Rc::new(Cell::new(-1));
        let commits = Rc::new(Cell::new(0));
        let (answer, count, weak) = (Rc::clone(&inner), Rc::clone(&commits), w.ui.as_weak());
        w.ui.global::<EditorModel>()
            .on_commit_tier_angle(move |_, _| {
                count.set(count.get() + 1);
                let ui = weak.upgrade().expect("the window lives");
                answer.set(ui.global::<TypedDrafts>().invoke_settle());
                slint::SharedString::new()
            });
        let drafts = w.ui.global::<TypedDrafts>();
        drafts.invoke_stage(a.as_str().into(), "35".into(), "34.5".into());
        assert_eq!(drafts.invoke_settle(), 0);
        assert_eq!(inner.get(), 0);
        assert_eq!(commits.get(), 1);
        drafts.invoke_stage(a.as_str().into(), "36".into(), "34.5".into());
        assert_eq!(drafts.invoke_settle(), 0);
        assert_eq!(commits.get(), 2, "the guard is off again");

        // A Tier form that cannot be saved ends the step before the drafts.
        for bad_angle in [false, true] {
            let w = wired();
            load(&w.ui, 2);
            let form = w.ui.global::<TierDraft>();
            if bad_angle {
                form.set_tier_angle("95".into());
            } else {
                form.set_tier_name("Main".into());
                let mut tier = w.state.borrow().design.tiers[2].clone();
                tier.angle_deg = 36.0;
                w.state
                    .borrow_mut()
                    .apply(Edit::ModifyTier { index: 2, tier })
                    .expect("the edit applies");
                refresh_editor_panel_stale(
                    &w.ui,
                    &w.render_ctx,
                    &w.state.borrow(),
                    &std::collections::BTreeSet::new(),
                );
            }
            let other = draft_of(&w, 1);
            let drafts = w.ui.global::<TypedDrafts>();
            drafts.invoke_stage(other.as_str().into(), "15.5".into(), "15".into());
            take_message(&w);
            assert_eq!(drafts.invoke_settle(), 2);
            let (message, kind) = take_message(&w);
            assert_eq!(kind, "error");
            if bad_angle {
                assert!(message.contains("exceeds 90"), "{message}");
            } else {
                assert_eq!(message, FORM_CONFLICT_TEXT);
            }
            assert_eq!(angle(&w, 1), 15.0_f64.to_bits());
            assert_eq!(
                drafts.invoke_text(other.as_str().into(), "15".into(), 0),
                "15.5"
            );
        }

        removed_fields_apply_what_they_can();
        a_removed_field_does_not_repeat_a_form_message();
    });
}

#[test]
fn a_note_and_an_offset_have_their_owner_rows() {
    const GONE_TEXT: &str = "The tier is gone, so the text typed for it was dropped.";
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<EditorModel>();
        let row = Rc::new(Cell::new(1));
        let answered = Rc::clone(&row);
        model.on_tier_form_row(move |_| answered.get());
        let asked = Calls::<bool>::default();
        let sink = asked.sink();
        model.on_saved_tier_annotation(move |_, cheater, _| {
            sink(cheater);
            "x".into()
        });
        let notes = Calls::<(String, String)>::default();
        let offsets = Calls::<(String, String)>::default();
        let (note_sink, offset_sink) = (notes.sink(), offsets.sink());
        model.on_commit_tier_note(move |key, text| {
            note_sink((key.to_string(), text.to_string()));
            "No.".into()
        });
        model.on_commit_tier_cheater(move |key, text| {
            offset_sink((key.to_string(), text.to_string()));
            "No.".into()
        });

        for (kind, cheater) in [("tier-note", false), ("tier-cheater", true)] {
            let id = format!("{kind}:7:flat:9");
            let (owner, key) = owner_of(&id).expect("the kind has an owner");
            assert_eq!((owner.kind, key), (kind, "7:flat:9"));
            assert_eq!(owner.gone, GONE_TEXT);
            row.set(1);
            assert_eq!((owner.saved)(&ui, key), Some(SharedString::from("x")));
            assert_eq!(asked.take(), [cheater]);
            row.set(-1);
            assert_eq!((owner.saved)(&ui, key), None);
            assert_eq!((owner.commit)(&ui, key, "y".into()), "No.");
            let call = ("7:flat:9".to_owned(), "y".to_owned());
            let (hit, miss) = if cheater {
                (&offsets, &notes)
            } else {
                (&notes, &offsets)
            };
            assert_eq!(hit.take(), [call]);
            assert_eq!(miss.take(), [] as [(String, String); 0]);
        }
    });
}

/// The width typed into a field that is gone reaches the design's callback once; a refused text
/// stays with its reason.
#[test]
fn a_draft_outlives_its_field_and_is_applied_without_it() {
    const REFUSAL: &str = "Girdle width must be a positive, finite number.";
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        setup_typed_drafts(&ui);
        let commits = Calls::<SharedString>::default();
        let sink = commits.sink();
        ui.global::<EditorModel>()
            .on_commit_stone_width(move |text| {
                sink(text);
                SharedString::new()
            });
        let drafts = ui.global::<TypedDrafts>();

        drafts.invoke_stage("stone-width".into(), "8".into(), "".into());
        drafts.invoke_settle_removed();
        assert_eq!(commits.take(), [SharedString::from("8")]);
        drafts.invoke_settle_removed();
        assert!(commits.take().is_empty(), "an applied draft is gone");

        let sink = commits.sink();
        ui.global::<EditorModel>()
            .on_commit_stone_width(move |text| {
                sink(text);
                REFUSAL.into()
            });
        drafts.invoke_stage("stone-width".into(), "abc".into(), "".into());
        drafts.invoke_settle_removed();
        assert_eq!(commits.take(), [SharedString::from("abc")]);
        assert_eq!(
            drafts.invoke_text("stone-width".into(), "".into(), 0),
            "abc"
        );
        assert_eq!(drafts.invoke_problem("stone-width".into(), 0), REFUSAL);
        drafts.invoke_settle_removed();
        assert!(commits.take().is_empty(), "a refused text is not tried again");
    });
}

/// A refusal does not stop the others and is told once; the kept draft stays untouched.
fn removed_fields_apply_what_they_can() {
    let w = wired();
    let (one, two, three) = (draft_of(&w, 1), draft_of(&w, 2), draft_of(&w, 3));
    let drafts = w.ui.global::<TypedDrafts>();
    drafts.invoke_stage(two.as_str().into(), "95".into(), "34.5".into());
    drafts.invoke_stage(one.as_str().into(), "15.5".into(), "15".into());
    drafts.invoke_stage(three.as_str().into(), "33".into(), "41".into());
    drafts.set_kept_open(three.as_str().into());
    take_message(&w);

    drafts.invoke_settle_removed();
    let (message, kind) = take_message(&w);
    assert_eq!(kind, "error");
    assert!(message.contains("exceeds 90"), "{message}");
    assert_eq!(angle(&w, 1), 15.5_f64.to_bits());
    assert_eq!(angle(&w, 2), 34.5_f64.to_bits());
    assert_eq!(angle(&w, 3), 41.0_f64.to_bits());
    assert!(
        drafts
            .invoke_problem(two.as_str().into(), 0)
            .contains("exceeds 90")
    );
    assert_eq!(
        drafts.invoke_text(three.as_str().into(), "41".into(), 0),
        "33"
    );

    drafts.invoke_settle_removed();
    assert_eq!(take_message(&w).0, "", "a known refusal is not told again");
}

/// A form with an error open is not asked; a conflict is told once and the drafts go on.
fn a_removed_field_does_not_repeat_a_form_message() {
    let w = wired();
    load(&w.ui, 2);
    w.ui.global::<TierDraft>().set_tier_angle("95".into());
    let model = w.ui.global::<EditorModel>();
    model.set_tier_form_error("Angle 95.00 is refused.".into());
    take_message(&w);
    w.ui.global::<TypedDrafts>().invoke_settle_removed();
    assert_eq!(take_message(&w).0, "");
    assert_eq!(
        model.get_tier_form_error().as_str(),
        "Angle 95.00 is refused."
    );
    assert_eq!(angle(&w, 2), 34.5_f64.to_bits());

    let w = wired();
    load(&w.ui, 2);
    w.ui.global::<TierDraft>().set_tier_name("Main".into());
    let mut tier = w.state.borrow().design.tiers[2].clone();
    tier.angle_deg = 36.0;
    w.state
        .borrow_mut()
        .apply(Edit::ModifyTier { index: 2, tier })
        .expect("the edit applies");
    refresh_editor_panel_stale(
        &w.ui,
        &w.render_ctx,
        &w.state.borrow(),
        &std::collections::BTreeSet::new(),
    );
    let one = draft_of(&w, 1);
    let drafts = w.ui.global::<TypedDrafts>();
    drafts.invoke_stage(one.as_str().into(), "15.5".into(), "15".into());
    take_message(&w);
    drafts.invoke_settle_removed();
    assert_eq!(take_message(&w).0, FORM_CONFLICT_TEXT);
    assert_eq!(angle(&w, 1), 15.5_f64.to_bits(), "the pass goes on");
    drafts.invoke_settle_removed();
    assert_eq!(take_message(&w).0, "");
}
