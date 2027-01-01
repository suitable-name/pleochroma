//! The inspector of the editor view: the height the cutter chose stays, the height that is
//! drawn is worked out from it.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EditorModel, EditorViewUnit, ElementHandle, GuideModel, GuideStepData,
    LayoutPart, find_id, on_ui_thread, pump,
};
use slint::{
    ComponentHandle, LogicalPosition, ModelRc, VecModel,
    platform::{PointerEventButton, WindowEvent},
};

use crate::tier_bench::TierBench;

fn settle() {
    pump(0);
    pump(200);
    pump(0);
}

fn height_of(ui: &EditorViewUnit) -> f32 {
    ElementHandle::find_by_element_type_name(ui, "EditorInspector")
        .next()
        .expect("the inspector is mounted")
        .size()
        .height
}

fn chosen(ui: &EditorViewUnit) -> f32 {
    ui.global::<EditorModel>().get_inspector_height()
}

fn near(left: f32, right: f32) -> bool {
    (left - right).abs() < 0.5
}

fn choose(bench: &TierBench, height: f32) {
    bench.ui.global::<EditorModel>().set_inspector_height(height);
    settle();
}

fn view_height(bench: &TierBench, height: f32) {
    bench.ui.set_view_height(height);
    settle();
}

/// Turns the wheel over the dock's left padding until the end of the dock is in sight: the
/// queries see only what is in the view.
fn scroll_dock_to_end(bench: &TierBench) {
    bench
        .ui
        .window()
        .dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(6.0, 200.0),
            delta_x: 0.0,
            delta_y: -4000.0,
        });
    pump(500);
    pump(0);
}

/// A bench with the chosen inspector height and the height of the view.
fn bench_with(height: f32, view: f32) -> TierBench {
    let bench = TierBench::new();
    choose(&bench, height);
    view_height(&bench, view);
    bench
}

/// Drags the split between the table and the inspector by `dy` in one move.
fn drag(bench: &TierBench, dy: f32) {
    let handle = ElementHandle::find_by_element_type_name(&bench.ui, "SplitHandle")
        .next()
        .expect("the handle is shown");
    let (at, size) = (handle.absolute_position(), handle.size());
    let from = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let to = LogicalPosition::new(from.x, from.y + dy);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position: from },
        WindowEvent::PointerPressed {
            position: from,
            button,
        },
        WindowEvent::PointerMoved { position: to },
        WindowEvent::PointerReleased {
            position: to,
            button,
        },
    ] {
        bench.ui.window().dispatch_event(event);
    }
    settle();
}

#[test]
fn a_short_window_leaves_the_chosen_height_alone() {
    on_ui_thread(|| {
        let bench = bench_with(520.0, 1400.0);
        let ui = &bench.ui;
        let model = ui.global::<EditorModel>();
        let drawn = height_of(ui);
        assert!(near(drawn, 520.0), "{drawn}");

        let back = |step: &str| {
            assert!(near(height_of(ui), 520.0), "{step}: {}", height_of(ui));
            assert!(near(chosen(ui), 520.0), "{step}: {}", chosen(ui));
        };

        view_height(&bench, 620.0);
        assert!(height_of(ui) < 520.0, "{}", height_of(ui));
        assert!(near(chosen(ui), 520.0));
        view_height(&bench, 1400.0);
        back("the window");

        // Less room than the least height: the view scrolls, the choice stays.
        view_height(&bench, 400.0);
        scroll_dock_to_end(&bench);
        assert!(height_of(ui) > 100.0);
        assert!(near(chosen(ui), 520.0));
        view_height(&bench, 1400.0);
        back("the smallest window");

        bench.press(AccessibleRole::Button, "Steps / Mirror");
        assert!(near(chosen(ui), 520.0));
        bench.press(AccessibleRole::Button, "Steps / Mirror");
        settle();
        back("steps and mirror");

        // Preform, Optimize, History and back to Tier.
        for tab in [1, 2, 4] {
            model.set_inspector_tab(tab);
            settle();
            assert!(near(chosen(ui), 520.0), "tab {tab}");
            model.set_inspector_tab(0);
            settle();
            back("a tab");
        }

        model.set_inspector_collapsed(true);
        settle();
        model.set_inspector_collapsed(false);
        settle();
        back("a folded inspector");
        model.set_tier_table_collapsed(true);
        settle();
        model.set_tier_table_collapsed(false);
        settle();
        back("a folded table");

        choose(&bench, 10.0);
        assert!(height_of(ui) > 100.0, "{}", height_of(ui));
        assert!(near(chosen(ui), 10.0));
    });
}

fn last_tier_in_dock(ui: &EditorViewUnit) -> bool {
    let dock = find_id(ui, "EditorView::dock-scroll");
    let list = find_id(ui, "EditorTierTable::table-focus");
    ElementHandle::find_by_element_type_name(ui, "TierTableRow").any(|row| {
        if row.accessible_role() != Some(AccessibleRole::ListItem)
            || !row.accessible_label().is_some_and(|label| label.starts_with("Tier 5,"))
            || row.accessible_item_selected() != Some(true)
        {
            return false;
        }
        let top = row.absolute_position().y;
        let height = row.size().height;
        height >= 50.0
            && [&dock, &list].into_iter().all(|viewport| {
                let edge = viewport.absolute_position().y;
                top >= edge - 0.5 && top + height <= edge + viewport.size().height + 0.5
            })
    })
}

fn scroll_dock_to_start(ui: &EditorViewUnit) {
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: LogicalPosition::new(6.0, 100.0),
        delta_x: 0.0,
        delta_y: 4000.0,
    });
    settle();
}

#[test]
fn only_an_explicit_tier_reveal_scrolls_the_outer_dock_and_it_can_reveal_again() {
    on_ui_thread(|| {
        let bench = bench_with(300.0, 230.0);
        let ui = &bench.ui;
        let model = ui.global::<EditorModel>();
        model.invoke_pick_tier(4);
        settle();
        assert_eq!(model.get_selected_tier_index(), 4);
        assert!(!last_tier_in_dock(ui), "a normal pick moved the outer dock");
        let serial = model.get_user_pick_serial();
        for _ in 0..2 {
            model.set_tier_reveal_identity("id-T".into());
            settle();
            assert!(last_tier_in_dock(ui), "the last tier is still clipped");
            assert_eq!(model.get_user_pick_serial(), serial);
            assert_eq!(model.get_tier_reveal_identity().as_str(), "");

            scroll_dock_to_start(ui);
            assert!(!last_tier_in_dock(ui), "a consumed request undid manual scrolling");
        }
    });
}

#[test]
fn a_pending_tier_reveal_survives_a_remount_but_a_new_pick_cancels_it() {
    on_ui_thread(|| {
        let bench = bench_with(300.0, 230.0);
        let ui = &bench.ui;
        let model = ui.global::<EditorModel>();
        for keep_selection in [true, false] {
            ui.set_shown(false);
            settle();
            model.invoke_pick_tier(4);
            model.set_tier_reveal_identity("id-T".into());
            settle();
            assert_eq!(model.get_tier_reveal_identity().as_str(), "id-T");
            if !keep_selection {
                model.invoke_pick_tier(0);
                settle();
                assert_eq!(model.get_tier_reveal_identity().as_str(), "");
            }
            ui.set_shown(true);
            settle();
            assert_eq!(last_tier_in_dock(ui), keep_selection);
            assert_eq!(model.get_tier_reveal_identity().as_str(), "");
        }
    });
}

#[test]
fn a_drag_writes_what_is_shown_and_nothing_at_the_limit() {
    on_ui_thread(|| {
        // Room to move, up and down.
        for (dy, expected) in [(-40.0, 560.0), (40.0, 480.0)] {
            let bench = bench_with(520.0, 1400.0);
            drag(&bench, dy);
            assert!(near(chosen(&bench.ui), expected), "{}", chosen(&bench.ui));
            assert!(near(height_of(&bench.ui), expected));
        }

        // A choice above what fits: up is against the limit and writes nothing.
        let bench = bench_with(900.0, 900.0);
        assert!(height_of(&bench.ui) < 900.0);
        drag(&bench, -10.0);
        assert!(near(chosen(&bench.ui), 900.0));

        // Down starts from what is shown.
        let bench = bench_with(900.0, 900.0);
        let shown = height_of(&bench.ui);
        drag(&bench, 10.0);
        assert!(near(chosen(&bench.ui), shown - 10.0), "{}", chosen(&bench.ui));

        // Far down ends at the least height.
        let bench = bench_with(520.0, 1400.0);
        drag(&bench, 2000.0);
        let least = height_of(&bench.ui);
        assert!(least > 100.0 && least < 520.0, "{least}");
        assert!(near(chosen(&bench.ui), least), "{}", chosen(&bench.ui));
    });
}

/// Opens a guide whose one step outlines `target`.
fn open_step(ui: &EditorViewUnit, target: &str) {
    let guide = ui.global::<GuideModel>();
    let step = GuideStepData {
        highlight_target: target.into(),
        ..GuideStepData::default()
    };
    guide.set_steps(ModelRc::new(VecModel::from(vec![step])));
    guide.set_open(true);
    settle();
}

fn close_guide(ui: &EditorViewUnit) {
    ui.global::<GuideModel>().set_open(false);
    settle();
}

#[test]
fn the_headers_report_their_fold() {
    on_ui_thread(|| {
        let bench = TierBench::of(&[]);
        let model = bench.ui.global::<EditorModel>();
        let told = Calls::<LayoutPart>::default();
        model.on_layout_edited(told.sink());

        bench.press(AccessibleRole::Button, "INSPECTOR");
        bench.press(AccessibleRole::Button, "TIERS (0)");
        assert_eq!(
            told.take(),
            [LayoutPart::InspectorFold, LayoutPart::TierTableFold]
        );

        // What the view and the program change reports nothing.
        model.set_inspector_collapsed(!model.get_inspector_collapsed());
        view_height(&bench, 600.0);
        assert_eq!(told.take(), [] as [LayoutPart; 0]);
    });
}

#[test]
fn a_drag_reports_the_inspector_height_once_and_nothing_at_the_limit() {
    on_ui_thread(|| {
        // Chosen height, view height, drag, the number of reports.
        for (height, view, dy, reports) in [
            (520.0, 1400.0, -40.0, 1),
            (520.0, 1400.0, 40.0, 1),
            (900.0, 900.0, -10.0, 0),
            (900.0, 900.0, 10.0, 1),
            (520.0, 1400.0, 2000.0, 1),
        ] {
            let bench = bench_with(height, view);
            let told = Calls::<LayoutPart>::default();
            bench
                .ui
                .global::<EditorModel>()
                .on_layout_edited(told.sink());
            drag(&bench, dy);
            let parts = told.take();
            assert_eq!(parts.len(), reports, "{height} {view} {dy}");
            assert!(
                parts.iter().all(|part| *part == LayoutPart::InspectorHeight),
                "{height} {view} {dy}"
            );
        }
    });
}

#[test]
fn a_lesson_grows_the_inspector_only_while_it_runs() {
    on_ui_thread(|| {
        let bench = bench_with(300.0, 1400.0);
        let ui = &bench.ui;
        let model = ui.global::<EditorModel>();

        for target in ["inspector_tier", "preform_tab", "optimize_tab", "history_tab"] {
            // The Tier tab's step also selects its tab.
            model.set_inspector_tab(i32::from(target == "inspector_tier"));
            model.set_inspector_collapsed(true);
            settle();
            open_step(ui, target);
            assert!(!model.get_inspector_collapsed(), "{target}");
            assert_eq!(model.get_inspector_tab(), 0, "{target}");
            assert!(height_of(ui) >= 459.5, "{target}: {}", height_of(ui));
            assert!(near(chosen(ui), 300.0), "{target}");
            close_guide(ui);
            assert!(near(height_of(ui), 300.0), "{target}: {}", height_of(ui));
        }

        model.set_tier_table_collapsed(true);
        settle();
        open_step(ui, "tier_table");
        assert!(!model.get_tier_table_collapsed());
        assert!(near(height_of(ui), 300.0), "{}", height_of(ui));
        close_guide(ui);

        model.set_inspector_collapsed(true);
        settle();
        open_step(ui, "design_settings");
        assert!(model.get_inspector_collapsed());
        assert!(near(chosen(ui), 300.0));
        close_guide(ui);

        // A choice above what the lesson asks for stays.
        let bench = bench_with(600.0, 1400.0);
        open_step(&bench.ui, "inspector_tier");
        assert!(near(height_of(&bench.ui), 600.0));

        // A drag during a lesson is the cutter's choice and outlives the lesson.
        let bench = bench_with(300.0, 1400.0);
        open_step(&bench.ui, "inspector_tier");
        let shown = height_of(&bench.ui);
        drag(&bench, -40.0);
        assert!(near(chosen(&bench.ui), shown + 40.0), "{}", chosen(&bench.ui));
        close_guide(&bench.ui);
        assert!(near(height_of(&bench.ui), shown + 40.0));

        // A view made while the guide is open makes room too.
        let bench = bench_with(300.0, 1400.0);
        bench.ui.set_shown(false);
        pump(0);
        open_step(&bench.ui, "inspector_tier");
        bench.ui.set_shown(true);
        settle();
        assert!(height_of(&bench.ui) >= 459.5, "{}", height_of(&bench.ui));
        assert!(near(chosen(&bench.ui), 300.0));
    });
}
