//! A press that changes nothing is told: the dropped press and the refused replacement.

use std::sync::{Arc, atomic::Ordering};

use pleochroma_cut_core::Edit;
use pleochroma_cut_test_support::app_source::source;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::variants::{ReplacementRefusal, replacement_edit};
use slint::ComponentHandle as _;

use super::{
    super::{
        setup::setup_explore_command_callbacks,
        types::{
            Choices, Command, Inputs, Outcome, Ready, Refusal, STALE_TEXT, Verdict, start_inputs,
        },
        update::{dropped_text, finish_update, refusal_words},
        window::{SERIAL, SESSION, Session, release_window_state},
    },
    base_analysis, template_design,
};
use crate::{PathBuilderModel, gui::editor::callbacks::test_window::TestWindow};

/// The open Split window of `w`, with `wants_apply` waiting.
fn session_with(w: &TestWindow, wants_apply: Option<Inputs>) {
    SESSION.set(Some(Session {
        command: Command::Split,
        tier: 0,
        design_id: w.state.borrow().current_design_id(),
        base: base_analysis(),
        choices: Arc::new(Choices::none()),
        shown: start_inputs("41".to_owned(), 1),
        ready: None,
        wants_apply,
        worker: None,
    }));
}

fn waiting_press() -> Option<Inputs> {
    SESSION.with_mut(|slot| {
        slot.as_ref()
            .and_then(|session| session.wants_apply.clone())
    })
}

fn session_is_open() -> bool {
    SESSION.with_mut(|slot| slot.is_some())
}

#[test]
fn a_dropped_press_names_its_button() {
    let sentence = |button: &str| {
        format!(
            "The numbers changed after you pressed {button}, so nothing was changed. Press \
             {button} again."
        )
    };
    assert_eq!(dropped_text(Command::Split), sentence("Split"));
    assert_eq!(dropped_text(Command::Merge), sentence("Merge"));
    assert_eq!(dropped_text(Command::Culet), sentence("Add"));
    assert_eq!(dropped_text(Command::Break), sentence("Add"));

    let literals: Vec<String> = source("ui/components/tier_builder_popover.slint")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect();
    for button in ["Add", "Split", "Merge"] {
        assert!(literals.iter().any(|text| text == button), "{button}");
    }
}

#[test]
fn a_refused_stone_leaves_the_press_to_be_judged() {
    on_ui_thread(|| {
        let design = template_design();
        let w = TestWindow::on(design.clone());
        setup_explore_command_callbacks(
            &w.ui,
            &w.state,
            &w.render_ctx,
            &w.preview_state,
            &w.solid_last_solved,
        );
        let model = w.ui.global::<PathBuilderModel>();
        model.set_builder_angle("41".into());
        model.set_builder_teeth(1);
        let before = w.state.borrow().design.clone();
        let a = start_inputs("40".to_owned(), 1);
        let b = start_inputs("41".to_owned(), 1);
        let refused = || Outcome::blank(&b).refused(Refusal::general("No."));
        let ready = || {
            let mut changed = design.clone();
            changed.tiers[0].angle_deg += 1.0;
            let mut outcome = Outcome::blank(&b);
            outcome.verdict = Verdict::Ready(Box::new(Ready {
                design: changed,
                history_label: "Split".to_owned(),
                done_text: "Split.".to_owned(),
            }));
            outcome
        };
        let serial = || SERIAL.load(Ordering::SeqCst);

        session_with(&w, Some(a.clone()));
        finish_update(&w.ui, serial(), refused());
        assert_eq!(model.get_builder_refusal(), "No.");
        assert_eq!(w.message().0, "");
        assert_eq!(waiting_press(), None);

        session_with(&w, Some(a));
        finish_update(&w.ui, serial(), ready());
        assert_eq!(
            w.message(),
            (dropped_text(Command::Split), "info".to_owned())
        );
        assert_eq!(w.state.borrow().design, before);

        w.ui.set_toast_visible(false);
        finish_update(&w.ui, serial(), ready());
        assert!(!w.ui.get_toast_visible(), "one message for one press");

        session_with(&w, Some(b.clone()));
        finish_update(&w.ui, serial() + 1, ready());
        assert!(!w.ui.get_toast_visible(), "an older build says nothing");
        assert_eq!(waiting_press(), Some(b.clone()));

        SESSION.set(None);
        finish_update(&w.ui, serial(), ready());
        assert!(!w.ui.get_toast_visible(), "no window, no message");

        session_with(&w, Some(b.clone()));
        w.state
            .borrow_mut()
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the width applies");
        finish_update(&w.ui, serial(), ready());
        assert_eq!(w.message().0, STALE_TEXT);
        assert!(!session_is_open(), "the window is closed");

        release_window_state();
        crate::gui::window_local::release_all();
    });
}

/// Both refusals of a commit: by the replacement and by the session.
#[test]
fn a_refused_split_does_not_speak_of_a_variant() {
    let mut design = template_design();
    design.ensure_tier_ids();
    design.next_tier_id = u64::MAX;
    let mut changed = design.clone();
    changed.tiers[0].angle_deg += 1.0;
    let refusal = replacement_edit(&design, &changed).expect_err("no identity is left");
    assert_eq!(
        refusal_words(&refusal),
        "The design has used up its tier identities, so nothing was changed. Save it, close it \
         and open it again."
    );
    assert_eq!(
        refusal_words(&ReplacementRefusal::Refused("Gear 0.".into())),
        "The design cannot take this change. Gear 0."
    );
}
