//! The gear pick, its dialog and Cancel.

use pleochroma_cut_core::{Edit, RemapRounding};
use pleochroma_cut_ui_units::on_ui_thread;
use slint::{ComponentHandle, Model, SharedString};

use super::{
    GearProposal, gear_proposal, setup_gear_apply_callback, setup_gear_remap_cancel_callback,
};
use crate::{
    EditorModel,
    gui::editor::{
        BUSY_EDIT_TEXT,
        callbacks::{
            test_window::{TestWindow, round_brilliant},
            tier_actions::materials_symmetry::edit_refusal,
        },
        state::EditorState,
    },
};

#[test]
fn a_gear_proposal_is_the_same_gear_a_refusal_or_a_remap() {
    let design = EditorState::fresh().design.clone();

    assert!(matches!(gear_proposal(&design, 96), GearProposal::SameGear));

    let GearProposal::Remap(pending, rows) = gear_proposal(&design, 80) else {
        panic!("80 teeth is a remap");
    };
    assert_eq!((pending.from_gear, pending.to_gear), (96, 80));
    assert_eq!((pending.symmetry_order, pending.mirror), (8, true));
    assert_eq!(pending.rounding, RemapRounding::Nearest);
    assert!(rows.is_empty(), "the design has no tiers");

    let GearProposal::Refused(text) = gear_proposal(&design, 0) else {
        panic!("no gear has 0 teeth");
    };
    let batch = Edit::Batch(vec![
        Edit::RemapIndices {
            from_gear: 96,
            to_gear: 0,
            rounding: RemapRounding::Nearest,
        },
        Edit::SetSchedule {
            gear_teeth: 0,
            symmetry_order: design.meta.symmetry_order,
            mirror: design.meta.mirror,
        },
    ]);
    assert_ne!(text, "");
    assert_eq!(Some(text), edit_refusal(&design, batch));
}

#[test]
fn picking_a_gear_says_whether_the_remap_dialog_opened() {
    on_ui_thread(|| {
        let w = TestWindow::on(EditorState::fresh().design.clone());
        let editor = w.ui.global::<EditorModel>();
        assert_eq!(editor.get_gear_options().row_count(), 0);
        assert_eq!(editor.get_gear_custom_index(), -1);
        setup_gear_apply_callback(&w.ui, &w.state);
        let listed = |model: slint::ModelRc<SharedString>| {
            model.iter().map(|row| row.to_string()).collect::<Vec<_>>()
        };
        assert_eq!(
            listed(editor.get_gear_options()),
            ["96", "80", "77", "72", "64", "120", "Custom"]
        );
        assert_eq!(
            listed(editor.get_gear_segments()),
            ["64", "72", "77", "80", "96", "120", "Other"]
        );
        assert_eq!(editor.get_gear_custom_index(), 6);
        let pick = |text: &str| editor.invoke_gear_apply(SharedString::from(text));
        let told = |text: &str, kind: &str| (text.to_owned(), kind.to_owned());

        let refused = [
            (
                "x",
                told("Gear tooth count 'x' is not a whole number.", "error"),
            ),
            (
                "-4",
                told("Gear tooth count must be a positive whole number.", "error"),
            ),
            (
                "721",
                told("Gear tooth count must be between 1 and 720.", "error"),
            ),
            ("96", told("Already using this gear.", "info")),
        ];
        for (text, message) in refused {
            assert!(!pick(text), "{text:?}");
            assert!(!editor.get_gear_remap_open(), "{text:?}");
            assert_eq!(w.message(), message, "{text:?}");
            assert!(w.state.borrow().pending_gear_remap.is_none());
        }

        let pending = || {
            w.state
                .borrow()
                .pending_gear_remap
                .as_ref()
                .map(|remap| (remap.from_gear, remap.to_gear))
        };
        for to in [80, 100] {
            let before = w.message();
            assert!(pick(&to.to_string()), "{to}");
            assert!(editor.get_gear_remap_open(), "{to}");
            assert_eq!(w.message(), before, "no new message");
            assert_eq!(editor.get_gear_remap_from_gear(), 96);
            assert_eq!(editor.get_gear_remap_to_gear(), to);
            assert_eq!(pending(), Some((96, to)));
            editor.set_gear_remap_open(false);
        }

        editor.on_flush_pending_nudges(|| true);
        assert!(!pick("72"));
        assert!(!editor.get_gear_remap_open());
        assert_eq!(w.message(), told(BUSY_EDIT_TEXT, "warning"));
        assert_eq!(pending(), Some((96, 100)), "the pending remap stays");
    });
}

#[test]
fn a_cancelled_gear_pick_leaves_the_segments_alone() {
    on_ui_thread(|| {
        let w = TestWindow::on(round_brilliant());
        setup_gear_apply_callback(&w.ui, &w.state);
        setup_gear_remap_cancel_callback(&w.ui, &w.state);
        let editor = w.ui.global::<EditorModel>();
        editor.set_gear_teeth(96);
        editor.set_gear_custom_text("96".into());
        let pending = || {
            w.state
                .borrow()
                .pending_gear_remap
                .as_ref()
                .map(|remap| (remap.from_gear, remap.to_gear))
        };
        let unchanged = || {
            let st = w.state.borrow();
            st.current_generation() == 0 && st.design.meta.gear_teeth == 96
        };

        editor.invoke_gear_apply("80".into());
        assert!(editor.get_gear_remap_open());
        assert_eq!(pending(), Some((96, 80)));
        assert_eq!(editor.get_gear_teeth(), 96);
        assert!(unchanged());

        // A mark that only a write can remove.
        editor.set_gear_custom_text("55".into());
        // Cancel with a remap pending, then with nothing pending.
        for round in ["pending", "nothing pending"] {
            editor.invoke_gear_remap_cancel();
            assert!(!editor.get_gear_remap_open(), "{round}");
            assert_eq!(pending(), None, "{round}");
            assert_eq!(editor.get_gear_teeth(), 96, "{round}");
            assert_eq!(editor.get_gear_custom_text().as_str(), "55", "{round}");
            assert!(unchanged(), "{round}");
        }

        editor.invoke_gear_apply("96".into());
        assert_eq!(
            w.message(),
            ("Already using this gear.".to_string(), "info".to_string())
        );
        assert!(!editor.get_gear_remap_open());
        assert_eq!(pending(), None);
    });
}
