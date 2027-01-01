//! The list of shape cuts, the menus and the saved plans of the Rough Planner.

mod popups;
mod saved;

use pleochroma_cut_ui_units::{
    AccessibleRole, AxisPanelUnit, Calls, CutListUnit, ElementHandle, ResultsColumnUnit, RoughCutRow,
    RoughPlanModel, RoughPlanResult, RoughPlanStoneGroup, RoughStoneRow, RoughUi, Zoning, click,
    exists, find, find_id, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::rc::Rc;

use crate::wrapping::wraps_at_words;

/// The link of the rule editor opens it without a question and folds it only when what is typed
/// could be applied.
#[test]
fn done_folds_the_rule_editor_only_when_its_numbers_are_good() {
    on_ui_thread(|| {
        let ui = AxisPanelUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let answer = Rc::new(std::cell::Cell::new(true));
        let calls = Calls::<()>::default();
        let (sink, answered) = (calls.sink(), Rc::clone(&answer));
        model.on_settle_fields(move || {
            sink(());
            answered.get()
        });
        model.set_axis_set(true);
        pump(0);
        let open = || ui.global::<RoughUi>().get_rule_open();
        let press = || {
            let name = if open() {
                "Done with the Orientation Rule"
            } else {
                "Change the Orientation Rule"
            };
            click(&find(&ui, AccessibleRole::Button, name));
            pump(0);
        };

        press();
        assert!(open());
        assert_eq!(calls.take().len(), 0);
        answer.set(false);
        press();
        assert!(open());
        assert_eq!(calls.take().len(), 1);
        answer.set(true);
        press();
        assert!(!open());
        assert_eq!(calls.take().len(), 1);
    });
}

#[test]
fn the_answer_to_a_click_is_seen_in_the_card_and_in_the_view() {
    const MISSED: &str = "The click missed the rough. Click on the rough itself.";
    const LINE: &str = "The crystal axis is set along the line between the two points.";
    const NORMAL: &str = "The crystal axis is set along the face's normal.";
    on_ui_thread(|| {
        let ui = AxisPanelUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        model.set_axis_set(true);
        for (pick, level, note, shows_note, sentence) in [
            (2, 2, MISSED, true, None),
            (2, 0, MISSED, false, Some(LINE)),
            (3, 0, MISSED, false, Some(LINE)),
            (1, 0, MISSED, false, Some(NORMAL)),
            (0, 3, MISSED, true, None),
            (0, 0, "", false, None),
        ] {
            model.set_axis_pick(pick);
            model.set_axis_note_level(level);
            model.set_axis_note(note.into());
            pump(0);
            assert_eq!(exists(&ui, MISSED), shows_note, "{pick} {level}");
            for text in [LINE, NORMAL] {
                assert_eq!(
                    exists(&ui, text),
                    sentence == Some(text),
                    "{pick} {level}: {text}"
                );
            }
        }
    });
}

struct Unit {
    ui: CutListUnit,
    rows: Rc<VecModel<RoughCutRow>>,
    edited: Calls<(i32, i32, String)>,
    committed: Calls<i32>,
}

fn unit(row: RoughCutRow) -> Unit {
    let ui = CutListUnit::new().expect("the unit is built");
    let rows = Rc::new(VecModel::from(vec![row]));
    let model = ui.global::<RoughPlanModel>();
    model.set_cuts(ModelRc::from(Rc::clone(&rows)));
    let edited = Calls::default();
    let sink = edited.sink();
    model.on_cut_field_edited(move |row, field, text| sink((row, field, text.to_string())));
    let committed = Calls::default();
    model.on_cut_field_committed(committed.sink());
    pump(0);
    Unit {
        ui,
        rows,
        edited,
        committed,
    }
}

impl Unit {
    fn field(&self, label: &str) -> ElementHandle {
        find(&self.ui, AccessibleRole::TextInput, label)
    }

    fn shown(&self, label: &str) -> String {
        self.field(label)
            .accessible_value()
            .map_or_default(|value| value.to_string())
    }

    /// Replaces the text of the field by typing `text` over it.
    fn type_over(&self, label: &str, text: &str) {
        click(&self.field(label));
        keys(&self.ui, "Ctrl+A");
        type_text(&self.ui, text);
    }

    fn change(&self, change: impl FnOnce(&mut RoughCutRow)) {
        let mut row = self.rows.row_data(0).expect("the row");
        change(&mut row);
        self.rows.set_row_data(0, row);
        pump(0);
    }
}

fn edge_row() -> RoughCutRow {
    RoughCutRow {
        kind: 0,
        a: "3".into(),
        b: "4".into(),
        ..RoughCutRow::default()
    }
}

#[test]
fn escape_and_the_button_tell_the_view_that_the_click_changed() {
    on_ui_thread(|| {
        let ui = CutListUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let seen: Calls<bool> = Calls::default();
        let sink = seen.sink();
        let weak = ui.as_weak();
        model.on_view_toggles_changed(move || {
            if let Some(ui) = weak.upgrade() {
                sink(ui.global::<RoughPlanModel>().get_face_from_view_armed());
            }
        });
        pump(0);

        click(&find(&ui, AccessibleRole::Button, "Face from View"));
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Face from View"));
        pump(600);
        assert_eq!(seen.take(), [true, false]);
    });
}

#[test]
fn the_more_time_button_names_its_limit_or_why_there_is_none() {
    const MORE: &str = "Plan Again with More Time";
    on_ui_thread(|| {
        let ui = ResultsColumnUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let calls = Calls::<()>::default();
        let sink = calls.sink();
        model.on_plan_more_time(move || sink(()));
        let look = || {
            let button = find(&ui, AccessibleRole::Button, MORE);
            let text = button
                .accessible_description()
                .map(|text| text.to_string());
            (button.accessible_enabled(), text.unwrap_or_default())
        };

        model.set_stopped_at_limit(true);
        model.set_more_time_secs(240);
        pump(0);
        assert_eq!(
            look(),
            (Some(true), "Plan again with a limit of 240 s.".to_string())
        );
        click(&find(&ui, AccessibleRole::Button, MORE));
        assert_eq!(calls.take().len(), 1);

        model.set_more_time_secs(0);
        pump(600);
        assert_eq!(
            look(),
            (
                Some(false),
                "The limit is the largest one already. Type 0 in Scan Plan Time Limit for a \
                 plan without a limit."
                    .to_string()
            )
        );
        click(&find(&ui, AccessibleRole::Button, MORE));
        assert_eq!(calls.take(), [] as [(); 0]);

        model.set_running(true);
        pump(0);
        assert!(!exists(&ui, MORE));
    });
}

/// The Layouts column with one layout, and what its save button asked for.
fn results_column() -> (ResultsColumnUnit, Calls<bool>) {
    let ui = ResultsColumnUnit::new().expect("the unit is built");
    let model = ui.global::<RoughPlanModel>();
    model.set_results(ModelRc::new(VecModel::from(vec![RoughPlanResult::default()])));
    let calls = Calls::default();
    model.on_begin_save(calls.sink());
    pump(0);
    (ui, calls)
}

#[test]
fn the_save_buttons_wait_for_a_running_save() {
    const HINT: &str = "Save every layout under a name. Star layouts first to save only those. \
                        Ctrl+S does the same.";
    on_ui_thread(|| {
        let (ui, calls) = results_column();
        let model = ui.global::<RoughPlanModel>();
        let saving_text = "Wait for the save to finish.";
        let running_text = "Wait for the plan to finish: saving reads the layouts it is producing.";
        let rows = [
            (false, false, true, HINT),
            (true, false, false, saving_text),
            (false, true, false, running_text),
            (true, true, false, saving_text),
        ];
        for (index, (saving, running, enabled, text)) in rows.into_iter().enumerate() {
            model.set_saving(saving);
            model.set_running(running);
            pump(600);
            let button = find(&ui, AccessibleRole::Button, "Save All");
            let said = button
                .accessible_description()
                .map_or_default(|said| said.to_string());
            assert_eq!(
                (button.accessible_enabled(), said),
                (Some(enabled), text.to_string())
            );
            if index < 2 {
                click(&button);
                pump(600);
            }
        }
        assert_eq!(calls.take(), [false]);
    });
}

#[test]
fn the_name_row_counts_the_stars_and_greys_save_without_one() {
    on_ui_thread(|| {
        let (ui, calls) = results_column();
        let model = ui.global::<RoughPlanModel>();
        model.set_keep_count(2);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Save 2 Starred Layouts"));
        assert_eq!(calls.take(), [true]);
        assert!(!model.get_save_selected_only(), "only Rust writes the flag");
    });
}

#[test]
fn the_reason_stands_above_the_layouts() {
    const REASON: &str = "The plan's rough color cannot be used: it was written by a newer \
                          version of the program.";
    on_ui_thread(|| {
        let (ui, _calls) = results_column();
        let zoning = ui.global::<Zoning>();
        zoning.set_colour_problem("".into());
        pump(0);
        assert!(!exists(&ui, REASON));

        zoning.set_colour_problem(REASON.into());
        pump(0);
        let sentence = find(&ui, AccessibleRole::Text, REASON);
        let width = sentence.size().width;
        assert!(width <= 372.0, "{width}");
        assert!(wraps_at_words(
            "ui/components/rough_planner/results_panel.slint",
            "colour_problem_text",
        ));
    });
}

/// The list shows its rows, else placeholders while a plan runs, else that there is none.
#[test]
fn the_list_is_empty_while_a_plan_runs() {
    on_ui_thread(|| {
        let ui = ResultsColumnUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        for (rows, running, row, empty) in [
            (1, false, true, false),
            (0, true, false, false),
            (0, false, false, true),
        ] {
            let layouts = vec![
                RoughPlanResult {
                    rank: 1,
                    ..RoughPlanResult::default()
                };
                rows
            ];
            model.set_results(ModelRc::new(VecModel::from(layouts)));
            model.set_running(running);
            pump(600);
            let state = (rows, running);
            assert_eq!(exists(&ui, "Star Layout 1"), row, "{state:?}");
            assert_eq!(exists(&ui, "No layouts yet"), empty, "{state:?}");
        }
    });
}

/// The names that follow a state say what the control shows in that state.
#[test]
fn the_corrected_names_are_spoken() {
    on_ui_thread(|| {
        the_axis_panel_speaks_its_names();
        the_layouts_column_speaks_its_names();
        a_layout_row_and_its_star_speak_their_names();
    });
}

fn the_axis_panel_speaks_its_names() {
    let ui = AxisPanelUnit::new().expect("the unit is built");
    let model = ui.global::<RoughPlanModel>();
    let picks = Calls::<i32>::default();
    model.on_axis_pick_start(picks.sink());
    model.set_axis_set(true);
    for pick in [1, 2, 3] {
        model.set_axis_pick(pick);
        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Cancel the Pick"));
    }
    assert_eq!(picks.take(), [0, 0, 0]);
    model.set_axis_pick(0);
    for (open, name, other) in [
        (false, "Change the Orientation Rule", "Done with the Orientation Rule"),
        (true, "Done with the Orientation Rule", "Change the Orientation Rule"),
    ] {
        ui.global::<RoughUi>().set_rule_open(open);
        pump(600);
        assert!(exists(&ui, name) && !exists(&ui, other), "{name}");
    }
}

fn the_layouts_column_speaks_its_names() {
    let ui = two_layouts();
    let model = ui.global::<RoughPlanModel>();
    for (kept, name) in [
        (0, "Save All"),
        (1, "Save 1 Starred Layout"),
        (2, "Save 2 Starred Layouts"),
    ] {
        model.set_keep_count(kept);
        pump(600);
        assert!(exists(&ui, name), "{name}");
    }
    model.set_stone_rows(ModelRc::new(VecModel::from(vec![RoughStoneRow::default()])));
    for (open, name) in [
        (false, "Stones and the Crystal Axis"),
        (true, "Hide Stones and the Crystal Axis"),
    ] {
        ui.global::<RoughUi>().set_stones_open(open);
        pump(600);
        assert!(exists(&ui, name), "{name}");
    }
    ui.global::<RoughUi>().set_stones_open(false);
    assert!(exists(&ui, "Show in Library: All Layouts"));
    assert!(!exists(&ui, concat!("Show All", " in Library")));

    open_the_design_rule(&ui);
    assert!(exists(&ui, "Follow Plan") && !exists(&ui, concat!("Follow ", "the Plan")));
    click(&find(&ui, AccessibleRole::Button, "Menu of Barion Oval"));
    pump(0);
    for name in [
        "Open in Editor: Barion Oval",
        "Show in Library: Barion Oval",
        "Exclude from Planner: Barion Oval",
    ] {
        assert!(exists(&ui, name), "{name}");
    }

    // A design that is left out, with a color to take over.
    let ui = two_layouts();
    ui.global::<Zoning>().set_colour_available(true);
    let out = RoughPlanStoneGroup {
        entry_id: 1,
        name: "Barion Oval".into(),
        linkable: true,
        excluded: true,
        ..RoughPlanStoneGroup::default()
    };
    ui.global::<RoughPlanModel>()
        .set_results(ModelRc::new(VecModel::from(vec![RoughPlanResult {
            groups: ModelRc::new(VecModel::from(vec![out])),
            ..RoughPlanResult::default()
        }])));
    pump(600);
    click(&find(&ui, AccessibleRole::Button, "Menu of Barion Oval"));
    pump(0);
    for name in ["Include in Planner: Barion Oval", "Use Color: Barion Oval"] {
        assert!(exists(&ui, name), "{name}");
    }
}

fn a_layout_row_and_its_star_speak_their_names() {
    let ui = ResultsColumnUnit::new().expect("the unit is built");
    ui.global::<RoughPlanModel>()
        .set_results(ModelRc::new(VecModel::from(vec![RoughPlanResult {
            rank: 3,
            total_ct: "1.2 ct".into(),
            yield_pct: "20 %".into(),
            stone_count: 1,
            ..RoughPlanResult::default()
        }])));
    pump(600);
    let star = find(&ui, AccessibleRole::Checkbox, "Star Layout 3");
    assert_eq!(star.accessible_checked(), Some(false));
    let row = "Layout 3: 1.2 ct, yield 20 %, 1 stone";
    assert!(exists(&ui, row));
    assert!(!exists(&ui, concat!("Keep ", "Result 3 for saving")));
}

const RULE_TITLE: &str = "Orientation rule: Rule for Barion Oval";
const RULE_DONE: &str = "Done with the Orientation Rule of This Design";

/// The Layouts column with two layouts of one design each; design 1 is selected in the first.
fn two_layouts() -> ResultsColumnUnit {
    let ui = ResultsColumnUnit::new().expect("the unit is built");
    let result = || {
        let groups = vec![RoughPlanStoneGroup {
            entry_id: 1,
            name: "Barion Oval".into(),
            linkable: true,
            ..RoughPlanStoneGroup::default()
        }];
        RoughPlanResult {
            groups: ModelRc::new(VecModel::from(groups)),
            ..RoughPlanResult::default()
        }
    };
    let model = ui.global::<RoughPlanModel>();
    model.set_results(ModelRc::new(VecModel::from(vec![result(), result()])));
    model.set_selected_result(0);
    model.set_selected_group(0);
    model.set_links_enabled(true);
    model.set_design_rule_entry(1);
    model.set_design_rule_title("Rule for Barion Oval".into());
    pump(0);
    ui
}

/// Chooses "Orientation Rule..." in the menu of the selected design.
fn open_the_design_rule(ui: &ResultsColumnUnit) {
    pump(600);
    click(&find(ui, AccessibleRole::Button, "Menu of Barion Oval"));
    pump(0);
    click(&find_id(ui, "DesignCard::rule_entry"));
    pump(600);
    assert!(exists(ui, RULE_TITLE), "the editor is open");
}

#[test]
fn the_rule_of_a_design_closes_with_done_and_with_another_design() {
    on_ui_thread(|| {
        let ui = two_layouts();
        let model = ui.global::<RoughPlanModel>();
        model.on_settle_fields(|| true);
        let closed = |how: &str| {
            pump(0);
            assert!(!exists(&ui, RULE_TITLE), "{how}");
            assert_eq!(ui.global::<RoughUi>().get_design_rule_id(), -1, "{how}");
        };
        let design = |entry: i32| {
            model.set_design_rule_entry(entry);
            pump(0);
        };
        let layout = |result: i32| {
            model.set_selected_result(result);
            pump(0);
        };
        assert!(!exists(&ui, RULE_TITLE));

        open_the_design_rule(&ui);
        click(&find(&ui, AccessibleRole::Button, RULE_DONE));
        closed("Done");

        open_the_design_rule(&ui);
        design(2);
        closed("another design");
        design(1);
        closed("design 1 again");

        open_the_design_rule(&ui);
        design(-1);
        design(1);
        closed("no design");

        open_the_design_rule(&ui);
        layout(1);
        closed("another layout");
        layout(0);
        closed("the first layout again");
    });
}

#[test]
fn done_keeps_the_editor_open_while_a_number_is_wrong() {
    on_ui_thread(|| {
        let ui = two_layouts();
        let answer = Rc::new(std::cell::Cell::new(false));
        let calls = Calls::<()>::default();
        let (sink, answered) = (calls.sink(), Rc::clone(&answer));
        ui.global::<RoughPlanModel>().on_settle_fields(move || {
            sink(());
            answered.get()
        });
        let open_for = || ui.global::<RoughUi>().get_design_rule_id();

        open_the_design_rule(&ui);
        click(&find(&ui, AccessibleRole::Button, RULE_DONE));
        pump(600);
        assert_eq!(open_for(), 1);
        answer.set(true);
        click(&find(&ui, AccessibleRole::Button, RULE_DONE));
        pump(0);
        assert_eq!(open_for(), -1);
        assert_eq!(calls.take().len(), 2);
    });
}

/// The status and the exclusion mark of a design card are lines of their own, and the card's
/// spoken description names them after the detail.
#[test]
fn a_design_card_shows_its_status_and_its_exclusion() {
    const DETAIL: &str = "5.10 x 5.10 x 3.40 mm, 0.62 ct each";
    const STATUS: &str = "matched by title";
    const OUT: &str = "Left out of future plans";
    on_ui_thread(|| {
        let ui = ResultsColumnUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let picked = Calls::<(i32, i32)>::default();
        let sink = picked.sink();
        model.on_select_group(move |result, group| sink((result, group)));
        let groups = Rc::new(VecModel::from(vec![RoughPlanStoneGroup::default()]));
        model.set_results(ModelRc::new(VecModel::from(vec![RoughPlanResult {
            groups: ModelRc::from(Rc::clone(&groups)),
            ..RoughPlanResult::default()
        }])));
        model.set_selected_result(0);

        for (detail, status, excluded, spoken) in [
            (DETAIL, "", false, DETAIL.to_string()),
            (DETAIL, STATUS, false, format!("{DETAIL}. {STATUS}")),
            (DETAIL, "", true, format!("{DETAIL}. {OUT}")),
            (DETAIL, STATUS, true, format!("{DETAIL}. {STATUS}. {OUT}")),
            ("", "", false, String::new()),
        ] {
            groups.set_row_data(
                0,
                RoughPlanStoneGroup {
                    count: 1,
                    name: "Barion Oval".into(),
                    detail: detail.into(),
                    status: status.into(),
                    excluded,
                    ..RoughPlanStoneGroup::default()
                },
            );
            pump(600);
            let row = (detail, status, excluded);
            assert_eq!(exists(&ui, STATUS), !status.is_empty(), "{row:?}");
            assert_eq!(exists(&ui, OUT), excluded, "{row:?}");
            let card = find(&ui, AccessibleRole::ListItem, "1 \u{00D7} Barion Oval");
            assert_eq!(
                card.accessible_description().unwrap_or_default().as_str(),
                spoken,
                "{row:?}"
            );
            if !status.is_empty() {
                click(&find(&ui, AccessibleRole::Text, STATUS));
                assert_eq!(picked.take(), [(0, 0)], "{row:?}");
            }
        }
    });
}

#[test]
fn a_cut_field_shows_the_rows_text_again_at_a_new_revision() {
    const A: &str = "Setback A (mm)";
    const B: &str = "Setback B (mm)";
    on_ui_thread(|| {
        let unit = unit(edge_row());

        unit.type_over(A, "abc");
        assert_eq!(unit.edited.take().pop(), Some((0, 0, "abc".to_string())));
        keys(&unit.ui, "Return");
        assert_eq!(unit.committed.take(), [0]);

        // The same text at a new revision.
        unit.change(|row| row.revision = 1);
        assert_eq!(unit.shown(A), "3");

        // Another field changes; the typed text stays.
        type_text(&unit.ui, "x");
        let typed = unit.shown(A);
        assert!(typed.contains('x'), "{typed}");
        unit.change(|row| row.b = "5".into());
        assert_eq!(unit.shown(A), typed);
        assert_eq!(unit.shown(B), "5");

        unit.change(|row| row.a = "7".into());
        assert_eq!(unit.shown(A), "7");

        keys(&unit.ui, "Return");
        assert_eq!(unit.committed.take(), [] as [i32; 0]);
    });
}

fn assert_follows_the_revision(row: RoughCutRow, fields: &'static [(&'static str, &'static str)]) {
    on_ui_thread(move || {
        let unit = unit(row);
        for (revision, &(label, text)) in (1..).zip(fields) {
            unit.type_over(label, "abc");
            assert_eq!(unit.shown(label), "abc", "{label}");
            unit.change(|row| row.revision = revision);
            assert_eq!(unit.shown(label), text, "{label}");
        }
    });
}

#[test]
fn every_number_field_of_a_cut_follows_the_revision() {
    assert_follows_the_revision(edge_row(), &[("Setback A (mm)", "3"), ("Setback B (mm)", "4")]);
    let corner = RoughCutRow {
        kind: 1,
        c: "5".into(),
        ..edge_row()
    };
    assert_follows_the_revision(
        corner,
        &[
            ("Setback A (mm)", "3"),
            ("Setback B (mm)", "4"),
            ("Setback C (mm)", "5"),
        ],
    );
    let face = RoughCutRow {
        kind: 2,
        azimuth: "10".into(),
        elevation: "20".into(),
        depth: "2".into(),
        ..RoughCutRow::default()
    };
    assert_follows_the_revision(
        face,
        &[
            ("Azimuth (\u{00B0})", "10"),
            ("Elevation (\u{00B0})", "20"),
            ("Depth (mm)", "2"),
        ],
    );
}
