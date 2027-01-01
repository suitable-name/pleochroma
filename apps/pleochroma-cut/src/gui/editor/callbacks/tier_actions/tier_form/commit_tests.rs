//! The Tier form's commit (`TierCommit`) without an inspector on screen.

use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

use pleochroma_cut_core::Edit;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{
    ConcaveFormData, EditorModel, EditorTierItem, GuideAllow, GuideModel, GuideStepData, TierCommit,
    TierDraft,
    gui::editor::{
        callbacks::{
            test_window::TestWindow,
            tier_actions::settle::tests::{load, wired},
        },
        view::refresh_editor_panel_stale,
    },
};

fn settle(w: &TestWindow) -> i32 {
    w.ui.global::<TierCommit>().invoke_settle()
}

fn save(w: &TestWindow) -> bool {
    w.ui.global::<TierCommit>().invoke_save()
}

fn angle(w: &TestWindow, row: usize) -> f64 {
    w.state.borrow().design.tiers[row].angle_deg
}

fn assert_angle(w: &TestWindow, row: usize, expected: f64) {
    assert_eq!(angle(w, row).to_bits(), expected.to_bits(), "row {row}");
}

fn undo_steps(w: &TestWindow) -> usize {
    w.state.borrow().history().len_undo()
}

/// Opens a lesson whose one step locks the forms it does not allow.
fn open_lesson(w: &TestWindow, tier_form: bool) {
    let guide = w.ui.global::<GuideModel>();
    let step = GuideStepData {
        allow: GuideAllow {
            tier_form,
            ..GuideAllow::default()
        },
        ..GuideStepData::default()
    };
    guide.set_steps(ModelRc::new(VecModel::from(vec![step])));
    guide.set_open(true);
}

fn refresh(w: &TestWindow) {
    refresh_editor_panel_stale(&w.ui, &w.render_ctx, &w.state.borrow(), &BTreeSet::new());
}

fn apply(w: &TestWindow, edit: Edit) {
    w.state.borrow_mut().apply(edit).expect("the edit applies");
    refresh(w);
}

fn set_angle(w: &TestWindow, text: &str) {
    w.ui.global::<TierDraft>().set_tier_angle(text.into());
}

/// Puts one concave row in the table and loads it into the form, as the inspector does.
fn load_concave_row(w: &TestWindow) {
    let model = w.ui.global::<EditorModel>();
    let item = EditorTierItem {
        kind: 1,
        ..EditorTierItem::default()
    };
    model.set_tiers(ModelRc::new(VecModel::from(vec![item])));
    model.set_tier_form_identities(ModelRc::new(VecModel::from(vec![SharedString::from(
        "0:concave:0",
    )])));
    model.on_concave_form_data(|_| ConcaveFormData {
        name: "Cup".into(),
        angle_deg: "40".into(),
        tool: "CON".into(),
        ..ConcaveFormData::default()
    });
    let draft = w.ui.global::<TierDraft>();
    draft.set_c_name("Cup".into());
    draft.set_c_angle("40".into());
    draft.set_c_tool(1);
    draft.set_loaded_tier_index(0);
    w.ui.global::<TierCommit>().invoke_snapshot_form();
}

#[test]
fn the_tier_forms_commit_applies_a_typed_change_or_says_it_cannot() {
    on_ui_thread(|| {
        // 1: no tier is loaded. 2: nothing was typed.
        let w = wired();
        w.ui.global::<TierDraft>().set_tier_name("P9".into());
        assert_eq!(settle(&w), 0);
        assert_eq!(undo_steps(&w), 0);
        let w = wired();
        load(&w.ui, 2);
        assert_eq!(settle(&w), 0);
        assert_eq!(undo_steps(&w), 0);

        // 3: a good angle. 6: the same while a lesson allows the form.
        for lesson in [false, true] {
            let w = wired();
            load(&w.ui, 2);
            set_angle(&w, "35.25");
            if lesson {
                open_lesson(&w, true);
            }
            assert_eq!(settle(&w), 0);
            assert_angle(&w, 2, 35.25);
            assert_eq!(undo_steps(&w), 1);
            assert!(!w.ui.global::<TierCommit>().get_form_dirty());
        }

        // 4: a bad angle.
        let w = wired();
        load(&w.ui, 2);
        set_angle(&w, "95");
        assert_eq!(settle(&w), 2);
        assert_angle(&w, 2, 34.5);
        let model = w.ui.global::<EditorModel>();
        assert!(model.get_tier_form_error().contains("exceeds 90"));
        assert_eq!(model.get_tier_form_error_field().as_str(), "angle");
        assert_eq!(w.ui.global::<TierDraft>().get_tier_angle().as_str(), "95");

        // 5: a lesson locks the form. 11: the form waits to be blanked.
        for waiting in [false, true] {
            let w = wired();
            load(&w.ui, 2);
            set_angle(&w, "35.25");
            if waiting {
                w.ui.global::<EditorModel>().set_form_reset_pulse(1);
            } else {
                open_lesson(&w, false);
            }
            assert_eq!(settle(&w), 0);
            assert_angle(&w, 2, 34.5);
            assert_eq!(undo_steps(&w), 0);
            assert_eq!(
                w.ui.global::<TierDraft>().get_tier_angle().as_str(),
                "35.25"
            );
        }

        // 7: a concave tier while the lesson does not allow concave tiers.
        let w = wired();
        load_concave_row(&w);
        w.ui.global::<TierDraft>().set_c_angle("41".into());
        open_lesson(&w, true);
        assert_eq!(settle(&w), 0);
        assert_eq!(undo_steps(&w), 0);
        assert_eq!(w.ui.global::<TierDraft>().get_c_angle().as_str(), "41");

        // 8: a row above was removed.
        let w = wired();
        load(&w.ui, 2);
        set_angle(&w, "35.25");
        apply(&w, Edit::RemoveTier { index: 0 });
        assert_eq!(settle(&w), 0);
        assert_eq!(w.ui.global::<TierDraft>().get_loaded_tier_index(), 1);
        assert_angle(&w, 1, 35.25);

        // 9: the design changed the loaded tier. 10: the loaded tier is gone.
        let w = wired();
        load(&w.ui, 2);
        w.ui.global::<TierDraft>().set_tier_name("Main".into());
        let mut tier = w.state.borrow().design.tiers[2].clone();
        tier.angle_deg = 36.0;
        apply(&w, Edit::ModifyTier { index: 2, tier });
        assert_eq!(settle(&w), 2);
        assert_angle(&w, 2, 36.0);
        let model = w.ui.global::<EditorModel>();
        assert_eq!(model.get_tier_form_error().as_str(), "");
        assert!(model.get_tier_form_conflict_pending());

        let w = wired();
        load(&w.ui, 2);
        set_angle(&w, "35.25");
        apply(&w, Edit::RemoveTier { index: 2 });
        assert_eq!(settle(&w), 2);
        let model = w.ui.global::<EditorModel>();
        assert_eq!(model.get_tier_form_error().as_str(), "");
        assert!(model.get_tier_form_conflict_pending());
    });
}

/// The six arguments of one flat save.
type FlatSave = (i32, String, i32, String, String, String);

/// Replaces both save handlers: the flat one records its arguments and raises `error` when it is
/// not empty, the concave one counts.
fn record_saves(
    w: &TestWindow,
    error: &'static str,
) -> (Rc<RefCell<Vec<FlatSave>>>, Rc<RefCell<usize>>) {
    let flat = Rc::new(RefCell::new(Vec::new()));
    let concave = Rc::new(RefCell::new(0));
    let model = w.ui.global::<EditorModel>();
    let (log, weak) = (Rc::clone(&flat), w.ui.as_weak());
    model.on_save_tier(move |index, angle, kind, text, name, indices| {
        log.borrow_mut().push((
            index,
            angle.to_string(),
            kind,
            text.to_string(),
            name.to_string(),
            indices.to_string(),
        ));
        if !error.is_empty()
            && let Some(ui) = weak.upgrade()
        {
            ui.global::<EditorModel>().set_tier_form_error(error.into());
        }
    });
    let count = Rc::clone(&concave);
    model.on_save_concave_tier(move |_, _| *count.borrow_mut() += 1);
    (flat, concave)
}

#[test]
fn the_forms_save_function_moved_without_a_change() {
    on_ui_thread(|| {
        // 1: a clean tier is not saved.
        let w = wired();
        let (flat, _) = record_saves(&w, "");
        load(&w.ui, 2);
        assert!(save(&w));
        assert!(flat.borrow().is_empty());

        // 2: a share value of the girdle and table kinds gets a percent sign.
        let draft = w.ui.global::<TierDraft>();
        let model = w.ui.global::<EditorModel>();
        for (kind, text, share, sent) in [
            (4, "2", true, "2%"),
            (4, "2", false, "2"),
            (5, "55", true, "55%"),
            (2, "0.6", true, "0.6"),
        ] {
            draft.set_tier_constraint_kind(kind);
            draft.set_tier_constraint_text(text.into());
            draft.set_tier_constraint_share(share);
            assert!(save(&w));
            assert_eq!(flat.borrow().last().expect("a save").3, sent);
            assert_eq!(model.get_tier_form_commit_identity().as_str(), "");
            assert_eq!(model.get_tier_form_commit_revision().as_str(), "");
        }

        // 3: a new tier, accepted and refused.
        let w = wired();
        let (flat, _) = record_saves(&w, "");
        w.ui.global::<TierDraft>().set_tier_name("P9".into());
        assert!(save(&w));
        assert_eq!(flat.borrow()[0].0, -1);
        let w = wired();
        let (_, _) = record_saves(&w, "No.");
        w.ui.global::<TierDraft>().set_tier_name("P9".into());
        assert!(!save(&w));
        assert!(w.ui.global::<TierCommit>().get_form_dirty());

        // 4: a concave tier.
        let w = wired();
        let (flat, concave) = record_saves(&w, "");
        load_concave_row(&w);
        w.ui.global::<TierDraft>().set_c_angle("41".into());
        assert!(save(&w));
        assert_eq!(*concave.borrow(), 1);
        assert!(flat.borrow().is_empty());

        // 5: a conflict waits for its answer.
        let w = wired();
        let (flat, _) = record_saves(&w, "");
        load(&w.ui, 2);
        set_angle(&w, "35");
        w.ui.global::<EditorModel>()
            .set_tier_form_conflict_pending(true);
        assert!(!save(&w));
        assert!(flat.borrow().is_empty());

        // 6: when a new tier's form counts as filled in.
        let w = wired();
        let commit = w.ui.global::<TierCommit>();
        let draft = w.ui.global::<TierDraft>();
        let model = w.ui.global::<EditorModel>();
        assert!(!commit.get_new_form_started());
        commit.invoke_snapshot_form();
        assert!(!commit.get_new_form_started());
        draft.set_tier_name("P9".into());
        assert!(commit.get_new_form_started());
        model.set_form_reset_pulse(1);
        assert!(commit.get_reset_waiting());
        assert!(!commit.get_new_form_started());
        model.set_form_reset_pulse(0);
        assert!(commit.get_new_form_started());
        draft.set_loaded_tier_index(2);
        assert!(!commit.get_new_form_started());

        discard_rows();
    });
}

/// 7: "Discard" on a saved flat tier, a concave tier, one that is gone and a new tier.
fn discard_rows() {
    let discard = |w: &TestWindow| w.ui.global::<TierCommit>().invoke_discard();
    let w = wired();
    load(&w.ui, 2);
    set_angle(&w, "95");
    let model = w.ui.global::<EditorModel>();
    model.set_tier_form_error("x".into());
    model.set_tier_form_error_field("angle".into());
    model.set_tier_form_conflict_pending(true);
    discard(&w);
    assert_eq!(w.ui.global::<TierDraft>().get_tier_angle().as_str(), "34.5");
    assert_eq!(model.get_tier_form_error().as_str(), "");
    assert_eq!(model.get_tier_form_error_field().as_str(), "");
    assert!(!model.get_tier_form_conflict_pending());
    assert!(!w.ui.global::<TierCommit>().get_form_dirty());

    for gone in [false, true] {
        let w = wired();
        load_concave_row(&w);
        let draft = w.ui.global::<TierDraft>();
        draft.set_c_angle("41".into());
        if gone {
            let model = w.ui.global::<EditorModel>();
            model.set_tiers(ModelRc::new(VecModel::from(Vec::<EditorTierItem>::new())));
            model.set_tier_form_identities(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
        }
        discard(&w);
        assert_eq!(draft.get_c_angle().as_str(), if gone { "" } else { "40" });
        assert_eq!(draft.get_loaded_tier_index(), if gone { -1 } else { 0 });
        assert!(!w.ui.global::<TierCommit>().get_form_dirty(), "gone: {gone}");
    }

    let w = wired();
    let commit = w.ui.global::<TierCommit>();
    let draft = w.ui.global::<TierDraft>();
    commit.invoke_snapshot_form();
    draft.set_tier_name("P9".into());
    draft.set_tier_angle("12".into());
    draft.set_tier_constraint_kind(2);
    discard(&w);
    assert_eq!(draft.get_tier_name().as_str(), "P9");
    assert_eq!(draft.get_tier_angle().as_str(), "12");
    assert_eq!(draft.get_tier_constraint_kind(), 2);
    assert!(commit.get_new_form_started());
}
