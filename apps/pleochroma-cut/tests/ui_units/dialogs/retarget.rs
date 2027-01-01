//! The Retarget dialog.

use crate::scrolling::turn_down;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, KeyboardHolder, KeyboardModel, PreferencesModel,
    RetargetCandidateItem, RetargetDialogUnit, RetargetModel, RetargetRowItem, click, click_at,
    exists, find, find_id, focus_path, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, LogicalPosition, ModelRc, VecModel, platform::WindowEvent};

const APPLY_HINT: &str = "Apply the new angles, the adjusted facet heights and the new material as one edit you can undo, then solve the design again.";
const SEARCH_HINT: &str = "Search for better crown and pavilion angles, starting from the Shift result. It runs in the background and can be cancelled. Every candidate is checked the same way Shift is.";
const CORRECT: &str = "Correct the crown fraction first.";

/// The percent error, scale by ratio, follow the pavilion, and whether the button stays on.
const RULES: [(&str, bool, bool, bool); 4] = [
    ("", false, false, true),
    ("no", false, false, false),
    ("no", true, false, true),
    ("no", false, true, true),
];

/// The dialog in the Advanced interface with a proposal that is ready to apply.
fn ready_dialog() -> RetargetDialogUnit {
    let ui = RetargetDialogUnit::new().expect("the unit is built");
    ui.global::<PreferencesModel>().set_simple_mode(false);
    let model = ui.global::<RetargetModel>();
    model.set_is_open(true);
    model.set_rows(ModelRc::new(VecModel::from(vec![
        RetargetRowItem::default(),
    ])));
    model.set_validity_state(2);
    pump(0);
    ui
}

/// Each of [`RULES`] at the button that `button` finds.
fn check_rules(ui: &RetargetDialogUnit, button: &dyn Fn() -> ElementHandle, hint: &str) {
    let model = ui.global::<RetargetModel>();
    for (error, by_ratio, follows, enabled) in RULES {
        model.set_crown_percent_error(error.into());
        model.set_scale_crown_by_ratio(by_ratio);
        model.set_crown_follows_pavilion(follows);
        pump(0);
        let case = format!("{error:?}, ratio {by_ratio}, follows {follows}");
        assert_eq!(button().accessible_enabled(), Some(enabled), "{case}");
        let expected = if enabled { hint } else { CORRECT };
        assert_eq!(
            button().accessible_description().as_deref(),
            Some(expected),
            "{case}"
        );
    }
}

/// How often the dialog asked to close, to leave the comparison and to apply.
struct Answers {
    closes: Calls<()>,
    compare_closes: Calls<()>,
    applies: Calls<()>,
}

impl Answers {
    /// Closes, comparison closes and applies since the last call.
    fn take(&self) -> [usize; 3] {
        [
            self.closes.take().len(),
            self.compare_closes.take().len(),
            self.applies.take().len(),
        ]
    }
}

/// A ready dialog that records its answers, with a keyboard that is on a control.
fn answering_dialog() -> (RetargetDialogUnit, Answers) {
    let ui = ready_dialog();
    ui.global::<KeyboardModel>()
        .on_holder(|| KeyboardHolder::Control);
    let answers = Answers {
        closes: Calls::default(),
        compare_closes: Calls::default(),
        applies: Calls::default(),
    };
    let model = ui.global::<RetargetModel>();
    let sink = answers.closes.sink();
    model.on_close(move || sink(()));
    let sink = answers.compare_closes.sink();
    model.on_compare_close(move || sink(()));
    let sink = answers.applies.sink();
    model.on_apply(move || sink(()));
    (ui, answers)
}

#[test]
fn escape_enter_and_a_click_beside_the_retarget_dialog() {
    on_ui_thread(|| {
        let (ui, answers) = answering_dialog();
        keys(&ui, "Return");
        assert_eq!(answers.take(), [0, 0, 1], "Return on a ready change");

        let (ui, answers) = answering_dialog();
        keys(&ui, "Escape");
        assert_eq!(answers.take(), [1, 0, 0], "Escape");
        assert!(!ui.global::<RetargetModel>().get_is_open());

        let (ui, answers) = answering_dialog();
        click_at(&ui, 5.0, 5.0);
        pump(0);
        assert_eq!(answers.take(), [1, 0, 0], "a press beside the card");

        let (ui, answers) = answering_dialog();
        ui.global::<RetargetModel>().set_is_busy(true);
        pump(0);
        keys(&ui, "Escape");
        click_at(&ui, 5.0, 5.0);
        keys(&ui, "Return");
        assert_eq!(answers.take(), [0, 0, 0], "while a search runs");
        assert!(ui.global::<RetargetModel>().get_is_open());

        let (ui, answers) = answering_dialog();
        ui.global::<RetargetModel>().set_validity_state(3);
        pump(0);
        keys(&ui, "Return");
        assert_eq!(
            answers.take(),
            [0, 0, 0],
            "Return on a change that is not valid"
        );

        let (ui, answers) = answering_dialog();
        ui.global::<RetargetModel>().set_compare_open(true);
        ui.global::<RetargetModel>().set_is_open(false);
        pump(0);
        keys(&ui, "Return");
        assert_eq!(answers.take(), [0, 0, 0], "Return in the comparison");
        keys(&ui, "Escape");
        assert_eq!(answers.take(), [0, 1, 0], "Escape in the comparison");

        let (ui, _answers) = answering_dialog();
        for key in ["Tab", "Shift+Tab"] {
            for press in 0..10 {
                keys(&ui, key);
                let path = focus_path(&ui);
                assert!(
                    path.iter().any(|name| name == "RetargetDialog"),
                    "{key} {press}: {path:?}"
                );
            }
        }
    });
}

#[test]
fn the_options_scroll_owns_the_material_and_leaves_apply_fixed() {
    on_ui_thread(|| {
        const OPTIONS: &str = "RetargetDialog::options-scroll";
        let (ui, answers) = answering_dialog();
        ui.set_short_view(true);
        let model = ui.global::<RetargetModel>();
        model.set_material_options(ModelRc::new(VecModel::from(vec![
            "Sapphire".into(),
            "Quartz".into(),
        ])));
        model.set_target_material_index(0);
        model.set_validity_state(1);
        pump(0);

        let body = find_id(&ui, OPTIONS);
        let behind = find_id(&ui, "RetargetDialogUnit::background-scroll");
        let marker = find_id(&ui, "RetargetDialogUnit::background-marker");
        let apply = find_id(&ui, "RetargetDialog::apply-button");
        let target = find(&ui, AccessibleRole::Combobox, "Target Material");
        let original = target.absolute_position();
        let marker_at = marker.absolute_position();
        let footer_at = apply.absolute_position();
        assert!(behind.size().width > body.size().width);
        assert!(behind.size().height > body.size().height);
        assert!(original.y >= body.absolute_position().y);
        assert!(footer_at.y >= body.absolute_position().y + body.size().height);
        assert_eq!(apply.accessible_enabled(), Some(false));
        click_at(
            &ui,
            footer_at.x + apply.size().width / 2.0,
            footer_at.y + apply.size().height / 2.0,
        );
        assert_eq!(answers.take(), [0, 0, 0]);

        turn_down(&ui, OPTIONS);
        assert!(target.absolute_position().y < original.y);
        assert_eq!(marker.absolute_position(), marker_at);
        assert_eq!(apply.absolute_position(), footer_at);

        let position = LogicalPosition::new(
            body.absolute_position().x + 4.0,
            body.absolute_position().y + body.size().height / 2.0,
        );
        ui.window().dispatch_event(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y: 1200.0,
        });
        pump(200);
        let target = find(&ui, AccessibleRole::Combobox, "Target Material");
        assert_eq!(target.absolute_position(), original);
        click(&target);
        keys(&ui, "Down");
        keys(&ui, "Return");
        assert_eq!(model.get_target_material_index(), 1);
        assert_eq!(
            answers.take(),
            [0, 0, 0],
            "picking the material does not apply",
        );

        model.set_validity_state(2);
        pump(0);
        assert_eq!(apply.accessible_enabled(), Some(true));
        click(&apply);
        assert_eq!(answers.take(), [0, 0, 1]);
    });
}

#[test]
fn retarget_candidate_clicks_and_keys_select_the_same_bounded_list() {
    on_ui_thread(|| {
        let ui = ready_dialog();
        let model = ui.global::<RetargetModel>();
        model.set_mode_index(1);
        model.set_candidates(ModelRc::new(VecModel::from(vec![
            RetargetCandidateItem {
                rank: 1,
                label: "First".into(),
                score: "80".into(),
                verdict: "Valid".into(),
                ..RetargetCandidateItem::default()
            },
            RetargetCandidateItem {
                rank: 2,
                label: "Last".into(),
                score: "79".into(),
                verdict: "Valid".into(),
                ..RetargetCandidateItem::default()
            },
        ])));
        let selected = Calls::default();
        let note = selected.sink();
        let weak = ui.as_weak();
        model.on_select_candidate(move |index| {
            note(index);
            if let Some(ui) = weak.upgrade() {
                ui.global::<RetargetModel>().set_selected_candidate(index);
            }
        });
        pump(0);
        let last = || find(&ui, AccessibleRole::ListItem, "2. Last, score 79, Valid");
        click(&last());
        assert_eq!(selected.take(), [1]);

        keys(&ui, "Down");
        assert_eq!(selected.take(), [] as [i32; 0]);
        keys(&ui, "Up");
        assert_eq!(selected.take(), [0]);
        keys(&ui, "Up");
        assert_eq!(selected.take(), [] as [i32; 0]);
        model.set_selected_candidate(-1);
        keys(&ui, "Space");
        assert_eq!(selected.take(), [0]);

        model.set_is_busy(true);
        pump(0);
        assert_eq!(last().accessible_enabled(), Some(false));
        keys(&ui, "Down");
        click(&last());
        assert_eq!(selected.take(), [] as [i32; 0]);
    });
}

#[test]
fn apply_says_why_it_waits() {
    type Change = fn(&RetargetModel<'_>);
    const CHECKING: &str = "Wait: the change is still being checked.";
    const NOT_VALID: &str =
        "The change is not valid, so it cannot be applied. The reasons are listed above.";
    const UNCHECKED: &str = "The change could not be checked, so it cannot be applied.";
    let cases: [(&str, Change, Option<&str>); 10] = [
        ("ready", |_| {}, None),
        (
            "busy",
            |model| model.set_is_busy(true),
            Some("Wait for the search to finish, or cancel it."),
        ),
        (
            "stale",
            |model| model.set_stale(true),
            Some("The design changed. Press Recompute."),
        ),
        (
            "no candidate picked",
            |model| {
                model.set_mode_index(1);
                model.set_selected_candidate(-1);
            },
            Some("Search, then pick one of the candidates first."),
        ),
        (
            "a candidate picked",
            |model| {
                model.set_mode_index(1);
                model.set_selected_candidate(0);
            },
            None,
        ),
        (
            "not checked yet",
            |model| model.set_validity_state(0),
            Some("Waiting for the check."),
        ),
        (
            "checking",
            |model| model.set_validity_state(1),
            Some(CHECKING),
        ),
        (
            "not valid",
            |model| model.set_validity_state(3),
            Some(NOT_VALID),
        ),
        (
            "uncheckable",
            |model| model.set_validity_state(4),
            Some(UNCHECKED),
        ),
        (
            "no rows",
            |model| {
                model.set_rows(ModelRc::new(VecModel::<RetargetRowItem>::default()));
                model.set_validity_state(0);
            },
            Some("There is no change to apply."),
        ),
    ];
    on_ui_thread(move || {
        for (case, change, reason) in cases {
            let ui = ready_dialog();
            change(&ui.global::<RetargetModel>());
            pump(0);
            let apply = find(&ui, AccessibleRole::Button, "Apply");
            assert_eq!(apply.accessible_enabled(), Some(reason.is_none()), "{case}");
            assert_eq!(
                apply.accessible_description().as_deref(),
                Some(reason.unwrap_or(APPLY_HINT)),
                "{case}"
            );
        }
    });
}

/// Whether something in the dialog has a label that starts with `start`.
fn shows_line_starting(ui: &RetargetDialogUnit, start: &'static str) -> bool {
    find(ui, AccessibleRole::Groupbox, "Retarget for Material")
        .query_descendants()
        .match_predicate(move |element| {
            element
                .accessible_label()
                .is_some_and(|label| label.starts_with(start))
        })
        .find_first()
        .is_some()
}

#[test]
fn a_design_that_does_not_solve_is_told_by_the_verdict() {
    const UNSOLVED: &str = "Could not be checked: the design does not solve.";
    on_ui_thread(|| {
        let ui = ready_dialog();
        ui.global::<PreferencesModel>().set_simple_mode(true);
        let model = ui.global::<RetargetModel>();
        let rows = ["Main", "Break"].map(|name| RetargetRowItem {
            name: name.into(),
            ..RetargetRowItem::default()
        });
        model.set_rows(ModelRc::new(VecModel::from(rows.to_vec())));
        let apply = || find(&ui, AccessibleRole::Button, "Apply");

        model.set_validity_state(4);
        model.set_validity_text(UNSOLVED.into());
        pump(0);
        for shown in [UNSOLVED, "Main", "Break"] {
            assert!(exists(&ui, shown), "{shown}");
        }
        assert_eq!(apply().accessible_enabled(), Some(false));
        assert_eq!(
            apply().accessible_description().as_deref(),
            Some("The change could not be checked, so it cannot be applied.")
        );
        assert!(!shows_line_starting(&ui, "Design does not solve:"));

        model.set_validity_state(2);
        model.set_validity_text("Valid: girdle 2.1 %".into());
        pump(0);
        assert_eq!(apply().accessible_enabled(), Some(true));

        model.set_rows(ModelRc::new(VecModel::<RetargetRowItem>::default()));
        pump(0);
        for gone in ["Main", "Break"] {
            assert!(!exists(&ui, gone), "{gone}");
        }
        assert_eq!(apply().accessible_enabled(), Some(false));
        assert_eq!(
            apply().accessible_description().as_deref(),
            Some("There is no change to apply.")
        );
    });
}

#[test]
fn the_two_forms_of_the_dialog_have_their_names() {
    on_ui_thread(|| {
        let ui = ready_dialog();
        let _ = find(&ui, AccessibleRole::Groupbox, "Retarget for Material");

        let ui = RetargetDialogUnit::new().expect("the unit is built");
        ui.global::<RetargetModel>().set_compare_open(true);
        pump(0);
        let _ = find(&ui, AccessibleRole::Groupbox, "Compare to Baseline");
        assert!(!exists(&ui, "Apply"));
    });
}

#[test]
fn an_unreadable_percent_stops_apply_and_search_only_while_it_counts() {
    on_ui_thread(|| {
        let ui = ready_dialog();
        check_rules(
            &ui,
            &|| find(&ui, AccessibleRole::Button, "Apply"),
            APPLY_HINT,
        );

        ui.global::<RetargetModel>().set_mode_index(1);
        pump(0);
        check_rules(
            &ui,
            &|| find(&ui, AccessibleRole::Button, "Search for Better Angles"),
            SEARCH_HINT,
        );
    });
}
