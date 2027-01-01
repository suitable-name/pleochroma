//! Parts of the Rough Planner screen: the Rough card's refusal block, the cut fields, the
//! planner's text fields, the places that fold them away and the Reason of a stone.

mod bar;
mod menus;
mod results;
mod saved;

use pleochroma_ui_kit::rows::sync_rows;
use pleochroma_web_ui_units::{
    AccessibleLiveness, AccessibleRole, Calls, ElementHandle, PlannerUi, RoughCutRow,
    RoughFinding, RoughPlanModel, RoughStoneRow, WebCutListUnit, WebDesignRuleUnit, WebFitViewUnit,
    WebPlanBlockUnit, WebPlanFieldUnit, WebPlannerLeftUnit, WebRoughCardUnit, WebStoneRowsUnit,
    click, exists, find, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{cell::Cell, rc::Rc};

/// The text field with the accessible name `label`.
fn input<C: ComponentHandle>(ui: &C, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::TextInput, label)
}

/// Replaces what stands in the field `label` by `text`, without Enter.
fn retype<C: ComponentHandle>(ui: &C, label: &str, text: &str) {
    click(&input(ui, label));
    keys(ui, "Ctrl+A");
    type_text(ui, text);
}

/// What the field `label` reads.
fn read<C: ComponentHandle>(ui: &C, label: &str) -> String {
    input(ui, label)
        .accessible_value()
        .map_or_default(|value| value.to_string())
}

#[test]
fn the_refusal_stands_above_the_scan_card_and_can_be_dismissed() {
    on_ui_thread(|| {
        let ui = WebRoughCardUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let dismissed = Calls::<String>::default();
        let sink = dismissed.sink();
        model.on_dismiss_scan_refusal(move || sink("dismissed".to_owned()));
        model.set_base_kind(3);
        model.set_scan_card_shown(true);
        model.set_scan_file("box.obj".into());
        model.set_scan_verdict(0);
        model.set_scan_findings(ModelRc::new(VecModel::from(vec![RoughFinding {
            text: "Repaired: 3 small holes filled".into(),
            level: 2,
            ..RoughFinding::default()
        }])));
        model.set_scan_refusal_file("bad.obj".into());
        model.set_scan_refusal_text("The file has no triangles.".into());
        pump(0);

        let lines = [
            "bad.obj",
            "refused",
            "The file has no triangles.",
            "This file was not used. The rough stays as it was.",
            "box.obj",
            "Repaired: 3 small holes filled",
        ];
        for line in lines {
            assert!(exists(&ui, line), "{line}");
        }
        let top = |label: &str| {
            find(&ui, AccessibleRole::Text, label)
                .absolute_position()
                .y
        };
        assert!(top("bad.obj") < top("box.obj"));
        click(&find(&ui, AccessibleRole::Button, "Dismiss"));
        assert_eq!(dismissed.take(), ["dismissed"]);

        model.set_mesh_busy(true);
        pump(0);
        assert!(!exists(&ui, "bad.obj"));
        model.set_mesh_busy(false);
        model.set_scan_refusal_text("".into());
        pump(0);
        assert!(!exists(&ui, "bad.obj"));
        assert!(exists(&ui, "box.obj"));
    });
}

/// What Rust tells the window about a rough and the job on it.
struct ScanState {
    base_kind: i32,
    mesh_busy: bool,
    card: bool,
    reading: bool,
    file: &'static str,
}

/// Sets `state` in the planner model of a unit window.
fn show_scan(model: &RoughPlanModel<'_>, state: &ScanState) {
    let busy_text = if state.mesh_busy {
        "Reading the mesh file..."
    } else {
        ""
    };
    model.set_materials(ModelRc::new(VecModel::from(vec![SharedString::from(
        "Quartz (SG 2.65)",
    )])));
    model.set_base_kind(state.base_kind);
    model.set_mesh_busy(state.mesh_busy);
    model.set_mesh_busy_text(busy_text.into());
    model.set_scan_card_shown(state.card);
    model.set_scan_reading(state.reading);
    model.set_scan_file(state.file.into());
    pump(0);
}

/// How many elements of `ui` are labelled `label`.
fn labelled<C: ComponentHandle>(ui: &C, label: &str) -> usize {
    ElementHandle::find_by_accessible_label(ui, label).count()
}

#[test]
fn the_browsers_card_view_and_plan_say_what_they_wait_for() {
    const READING: &str = "Reading the scan...";
    const NO_SCAN: &str = "No scan chosen yet";
    const VIEW_LINE: &str = "The window stays usable meanwhile.";
    let row = |base_kind, mesh_busy, card, reading, file| ScanState {
        base_kind,
        mesh_busy,
        card,
        reading,
        file,
    };
    on_ui_thread(move || {
        let card = WebRoughCardUnit::new().expect("the unit is built");
        let view = WebFitViewUnit::new().expect("the unit is built");
        let plan = WebPlanBlockUnit::new().expect("the unit is built");
        let rows = [
            row(0, false, false, false, ""),
            row(0, true, true, true, ""),
            row(0, false, true, false, ""),
            row(3, false, true, false, "box.obj"),
            row(3, true, true, false, "box.obj"),
            row(0, true, false, false, ""),
        ];
        for (index, state) in rows.iter().enumerate() {
            let number = index + 1;
            show_scan(&card.global::<RoughPlanModel>(), state);
            show_scan(&view.global::<RoughPlanModel>(), state);
            show_scan(&plan.global::<RoughPlanModel>(), state);

            let choose = exists(&card, "Choose File...");
            assert_eq!(exists(&card, READING), number == 2, "row {number}");
            assert_eq!(exists(&card, NO_SCAN), number == 3, "row {number}");
            assert_eq!(choose, number == 3, "row {number}");
            let has_scan = number == 4 || number == 5;
            assert_eq!(exists(&card, "box.obj"), has_scan, "row {number}");
            assert_eq!(exists(&card, "Scan Menu"), has_scan, "row {number}");
            let unit_box = exists(&card, "Unit of the Numbers in a Mesh File");
            assert_eq!(unit_box, number == 3 || number == 4, "row {number}");

            assert_eq!(exists(&view, VIEW_LINE), number == 2, "row {number}");

            let for_scan = exists(&plan, "waits for the scan");
            let for_mesh = exists(&plan, "waits for the mesh");
            assert_eq!(for_scan, number == 2, "row {number}");
            assert_eq!(for_mesh, number >= 5, "row {number}");

            // The job's name stands on the card and, for another job, under the form.
            let lines = match number {
                2 | 6 => 1,
                5 => 2,
                _ => 0,
            };
            let shown = labelled(&card, "Reading the mesh file...");
            assert_eq!(shown, lines, "row {number}");
        }
    });
}

/// A cut row of `kind` whose six texts read "3".
fn cut_row(kind: i32) -> RoughCutRow {
    RoughCutRow {
        kind,
        title: "Cut".into(),
        a: "3".into(),
        b: "3".into(),
        c: "3".into(),
        azimuth: "3".into(),
        elevation: "3".into(),
        depth: "3".into(),
        ..RoughCutRow::default()
    }
}

#[test]
fn a_browser_cut_field_shows_the_rows_text_again_at_a_new_revision() {
    on_ui_thread(|| {
        let ui = WebCutListUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let committed = Calls::<i32>::default();
        model.on_cut_field_committed(committed.sink());
        let kinds: [(i32, &[&str]); 3] = [
            (0, &["Setback A (mm)", "Setback B (mm)"]),
            (1, &["Setback A (mm)", "Setback B (mm)", "Setback C (mm)"]),
            (2, &["Azimuth (\u{b0})", "Elevation (\u{b0})", "Depth (mm)"]),
        ];
        let rows = Rc::new(VecModel::from(vec![cut_row(0)]));
        model.set_cuts(ModelRc::from(Rc::clone(&rows)));
        for (kind, labels) in kinds {
            rows.set_vec(vec![cut_row(kind)]);
            pump(0);
            for (revision, &label) in (1..).zip(labels) {
                retype(&ui, label, "abc");
                keys(&ui, "Return");
                rows.set_row_data(
                    0,
                    RoughCutRow {
                        revision,
                        ..cut_row(kind)
                    },
                );
                pump(0);
                assert_eq!(read(&ui, label), "3", "{label}");
            }
        }

        let revision = 3;
        let _ = committed.take();
        retype(&ui, "Depth (mm)", "x");
        rows.set_row_data(
            0,
            RoughCutRow {
                revision,
                elevation: "5".into(),
                ..cut_row(2)
            },
        );
        pump(0);
        assert_eq!(read(&ui, "Elevation (\u{b0})"), "5");
        assert_eq!(read(&ui, "Depth (mm)"), "x");
        rows.set_row_data(
            0,
            RoughCutRow {
                revision,
                elevation: "5".into(),
                depth: "7".into(),
                ..cut_row(2)
            },
        );
        pump(0);
        assert_eq!(read(&ui, "Depth (mm)"), "7");
        keys(&ui, "Return");
        assert_eq!(committed.take(), [] as [i32; 0]);
    });
}

#[test]
fn a_refused_planner_field_says_why_until_the_next_key() {
    on_ui_thread(|| {
        let ui = WebPlanFieldUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let committed = Calls::<String>::default();
        let sink = committed.sink();
        ui.on_committed(move || sink("committed".to_owned()));
        ui.set_text("10".into());
        pump(0);
        let says = || {
            input(&ui, "Tilt (deg)")
                .accessible_description()
                .map_or_default(|text| text.to_string())
        };
        assert_eq!(says(), "The angle.");

        model.set_refused_text("Tilt must be a number in degrees.".into());
        model.set_refused_field("axis-turn".into());
        pump(0);
        assert_eq!(says(), "The angle.");
        model.set_refused_field("axis-tilt".into());
        pump(0);
        assert_eq!(says(), "Tilt must be a number in degrees.");

        keys(&ui, "Tab");
        type_text(&ui, "3");
        pump(0);
        assert_eq!(says(), "The angle.");
        assert_eq!(model.get_refused_field(), "");
        keys(&ui, "Return");
        keys(&ui, "Return");
        assert_eq!(committed.take(), ["committed"]);
    });
}

/// Answers `settle_fields` with `answer` and counts the questions.
fn answer_settle(model: &RoughPlanModel<'_>) -> (Rc<Cell<bool>>, Rc<Cell<u32>>) {
    let answer = Rc::new(Cell::new(false));
    let asked = Rc::new(Cell::new(0));
    let (said, count) = (Rc::clone(&answer), Rc::clone(&asked));
    model.on_settle_fields(move || {
        count.set(count.get() + 1);
        said.get()
    });
    (answer, asked)
}

/// Clicks the button `label` and lets the window follow.
fn press<C: ComponentHandle>(ui: &C, label: &str) {
    click(&find(ui, AccessibleRole::Button, label));
    pump(0);
}

#[test]
fn an_editor_of_the_browser_planner_folds_only_when_its_numbers_are_good() {
    on_ui_thread(|| {
        let ui = WebPlannerLeftUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let (answer, asked) = answer_settle(&model);
        model.set_open_step(0);
        pump(0);
        press(&ui, "Step 2: Shape Cuts");
        assert_eq!(model.get_open_step(), 0);
        answer.set(true);
        press(&ui, "Step 2: Shape Cuts");
        assert_eq!(model.get_open_step(), 2);
        assert_eq!(asked.get(), 2);

        model.set_axis_available(true);
        model.set_axis_set(true);
        model.set_open_step(1);
        pump(0);
        asked.set(0);
        answer.set(false);
        let rule = || ui.global::<PlannerUi>().get_rule_open();
        press(&ui, "Change the Orientation Rule");
        assert!(rule());
        assert_eq!(asked.get(), 0);
        press(&ui, "Done with the Orientation Rule");
        assert!(rule());
        answer.set(true);
        press(&ui, "Done with the Orientation Rule");
        assert!(!rule());
        assert_eq!(asked.get(), 2);

        let design = WebDesignRuleUnit::new().expect("the unit is built");
        let (answer, asked) = answer_settle(&design.global::<RoughPlanModel>());
        design.global::<PlannerUi>().set_design_rule_id(7);
        let shown = || design.global::<PlannerUi>().get_design_rule_id();
        pump(0);
        press(&design, "Done with the Orientation Rule of This Design");
        assert_eq!(shown(), 7);
        answer.set(true);
        press(&design, "Done with the Orientation Rule of This Design");
        assert_eq!(shown(), -1);
        assert_eq!(asked.get(), 2);
    });
}

/// The row of stone `stone` with `reason`.
fn stone_row(stone: i32, reason: &str, locked: bool) -> RoughStoneRow {
    RoughStoneRow {
        stone,
        title: "Stone".into(),
        reason: reason.into(),
        locked,
        ..RoughStoneRow::default()
    }
}

/// The Reason field of the row at `index`.
fn reason_field(ui: &WebStoneRowsUnit, index: usize) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, "Reason")
        .filter(|element| element.accessible_role() == Some(AccessibleRole::TextInput))
        .nth(index)
        .expect("the Reason field")
}

/// What the Reason field of the row at `index` reads.
fn reason_of(ui: &WebStoneRowsUnit, index: usize) -> String {
    reason_field(ui, index)
        .accessible_value()
        .map_or_default(|value| value.to_string())
}

/// The row of stone 0 with `note` at `level`, offering Re-Fit, or with `turns` Free
/// Orientation.
fn noted_row(note: &str, level: i32, working: bool, turns: bool) -> RoughStoneRow {
    RoughStoneRow {
        title: "Stone 1: Oval".into(),
        can_pose: true,
        can_refit: !turns,
        can_free: turns,
        note: note.into(),
        note_level: level,
        working,
        ..RoughStoneRow::default()
    }
}

/// The row shows its note, says it, greys its buttons with a reason while the stone is worked
/// on and leaves the Reason usable; a refused value of a design's rule stands at the rule.
#[test]
fn a_stone_row_of_the_browser_shows_its_note_and_greys_its_buttons() {
    const BUSY: &str = "This stone is still being worked on.";
    const FITTING: &str = "Fitting the piece again...";
    const NONE_FITS: &str = "No stone of this design fits the piece under the rule.";
    const REFUSED: &str = "Tolerance must be a number in degrees.";
    on_ui_thread(|| {
        let ui = WebStoneRowsUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let calls = Calls::<(i32, i32, String)>::default();
        let sink = calls.sink();
        model.on_stone_action(move |stone, action, text: SharedString| {
            sink((stone, action, text.to_string()));
        });
        let show = |row: RoughStoneRow| {
            model.set_stone_rows(ModelRc::new(VecModel::from(vec![row])));
            pump(0);
        };
        let button = |label: &str| find(&ui, AccessibleRole::Button, label);
        let segment = |label: &str| find(&ui, AccessibleRole::RadioButton, label);
        let live = |text: &str| find(&ui, AccessibleRole::Text, text).accessible_live_region();

        show(noted_row("", 0, false, false));
        assert!(!exists(&ui, FITTING));
        click(&button("Re-Fit"));
        assert_eq!(calls.take(), [(0, 2, String::new())]);

        show(noted_row(FITTING, 0, true, false));
        assert!(exists(&ui, FITTING));
        for element in [
            segment("1"),
            segment("2"),
            segment("3"),
            segment("4"),
            button("Re-Fit"),
            button("Lock"),
        ] {
            assert_eq!(element.accessible_enabled(), Some(false));
            assert_eq!(element.accessible_description().as_deref(), Some(BUSY));
        }
        click(&button("Re-Fit"));
        assert_eq!(calls.take(), [] as [(i32, i32, String); 0]);
        click(&find(&ui, AccessibleRole::TextInput, "Reason"));
        type_text(&ui, "crack");
        keys(&ui, "Return");
        assert_eq!(calls.take(), [(0, 4, "crack".to_owned())]);

        show(noted_row(NONE_FITS, 3, false, false));
        assert_eq!(live(NONE_FITS), Some(AccessibleLiveness::Assertive));
        assert_eq!(button("Re-Fit").accessible_enabled(), Some(true));
        assert_eq!(button("Lock").accessible_enabled(), Some(true));
        show(noted_row("The piece was fitted again.", 1, false, false));
        assert_eq!(
            live("The piece was fitted again."),
            Some(AccessibleLiveness::Polite)
        );

        show(noted_row(FITTING, 0, true, true));
        assert_eq!(
            button("Free Orientation").accessible_enabled(),
            Some(false)
        );

        let rule = WebDesignRuleUnit::new().expect("the unit is built");
        let rule_model = rule.global::<RoughPlanModel>();
        pump(0);
        assert!(!exists(&rule, REFUSED));
        rule_model.set_design_rule_error(REFUSED.into());
        pump(0);
        assert!(exists(&rule, REFUSED));
    });
}

#[test]
fn a_reason_field_of_the_browser_tells_every_key_and_keeps_the_keyboard() {
    on_ui_thread(|| {
        let ui = WebStoneRowsUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let rows = Rc::new(VecModel::from(vec![
            stone_row(3, "", false),
            stone_row(4, "", false),
        ]));
        model.set_stone_rows(ModelRc::from(Rc::clone(&rows)));
        let typed = Calls::<(i32, String)>::default();
        let sink = typed.sink();
        let echoed = Rc::clone(&rows);
        model.on_stone_reason_edited(move |stone, text| {
            sink((stone, text.to_string()));
            for index in 0..echoed.row_count() {
                if let Some(mut row) = echoed.row_data(index).filter(|row| row.stone == stone) {
                    row.reason = text.clone();
                    echoed.set_row_data(index, row);
                }
            }
        });
        pump(0);

        click(&reason_field(&ui, 1));
        type_text(&ui, "ab");
        sync_rows(
            &model.get_stone_rows(),
            vec![stone_row(3, "", true), stone_row(4, "ab", false)],
            |row| row.stone,
            |list| model.set_stone_rows(list),
        );
        pump(0);
        type_text(&ui, "c");
        pump(0);
        assert_eq!(
            typed.take(),
            [
                (4, "a".to_owned()),
                (4, "ab".to_owned()),
                (4, "abc".to_owned())
            ]
        );
        assert_eq!(reason_of(&ui, 1), "abc");

        rows.set_row_data(1, stone_row(4, "", false));
        pump(0);
        assert_eq!(reason_of(&ui, 1), "");
        assert_eq!(reason_of(&ui, 0), "");
    });
}
