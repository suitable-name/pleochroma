//! The Rough Planner's 3D view: its keys, its tooltip card, its Rough | Layout switch, its
//! hints, its pick banner and its bottom bar with the design legend and the scan key.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, FitViewUnit, OverflowRow, RoughPlanModel, RoughPlanResult,
    RoughPlanStoneGroup, click, exists, exists_id, find, find_id, focus_path, holds_focus, keys,
    on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::keyboard_step::answer_steps;

const PICTURE: &str = "The Rough with Its Cuts, in 3D";

fn unit() -> FitViewUnit {
    let ui = FitViewUnit::new().expect("the unit is built");
    pump(0);
    ui
}

#[test]
fn the_keys_of_the_picture_ask_for_a_view_key_and_the_press_tells_its_place() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<RoughPlanModel>();
        let key = Calls::<i32>::default();
        model.on_view_key(key.sink());
        let begun = Calls::<(f32, f32)>::default();
        let sink = begun.sink();
        model.on_view_drag_begin(move |x, y| sink((x, y)));
        let orbited = Calls::<(f32, f32)>::default();
        let sink = orbited.sink();
        model.on_view_orbit(move |x, y| sink((x, y)));
        let zoomed = Calls::<f32>::default();
        model.on_view_zoom(zoomed.sink());
        let preset = Calls::<i32>::default();
        model.on_view_preset(preset.sink());

        click(&find(&ui, AccessibleRole::Image, PICTURE));
        assert_eq!(begun.take(), [(450.0, 300.0)]);
        // The test click moves the pointer to the same place before it lets go: a drag step of
        // nothing.
        assert_eq!(orbited.take(), [(0.0, 0.0)]);
        pump(600);

        for chord in ["Left", "Right", "Up", "Down"] {
            keys(&ui, chord);
        }
        // A "+" alone is no chord, so the three zoom keys are typed.
        for text in ["+", "=", "-"] {
            type_text(&ui, text);
        }
        keys(&ui, "Home");
        keys(&ui, "A");

        assert_eq!(key.take(), [0, 1, 2, 3, 4, 4, 5, 6]);
        assert_eq!(begun.take(), [] as [(f32, f32); 0]);
        assert_eq!(orbited.take(), [] as [(f32, f32); 0]);
        assert_eq!(zoomed.take(), [] as [f32; 0]);
        assert_eq!(preset.take(), [] as [i32; 0]);
    });
}

#[test]
fn the_tooltip_card_stands_14_by_18_px_from_the_pointer() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<RoughPlanModel>();
        model.set_hover_tip_title("Stone 1".into());
        model.set_hover_tip_lines(ModelRc::new(VecModel::from(vec!["0.62 ct".into()])));
        model.set_hover_tip_visible(true);

        // Where the card stands in the view area, and its size.
        let card = |x: f32, y: f32| {
            model.set_hover_tip_x(x);
            model.set_hover_tip_y(y);
            pump(0);
            let area = find(&ui, AccessibleRole::Image, PICTURE).absolute_position();
            let card = find_id(&ui, "FitView::tip_card");
            let at = card.absolute_position();
            ((at.x - area.x, at.y - area.y), card.size())
        };
        let near = |at: (f32, f32), expected: (f32, f32)| {
            assert!(
                (at.0 - expected.0).abs() < 0.5 && (at.1 - expected.1).abs() < 0.5,
                "{at:?}, expected {expected:?}"
            );
        };

        let (at, _) = card(100.0, 100.0);
        near(at, (114.0, 118.0));
        let (at, size) = card(890.0, 100.0);
        near(at, (900.0 - size.width - 8.0, 118.0));
        let (at, size) = card(100.0, 590.0);
        near(at, (114.0, 600.0 - size.height - 8.0));

        model.set_hover_tip_visible(false);
        pump(0);
        assert!(!exists(&ui, "Stone 1"));
    });
}

/// Sizes the unit's window and lets the layout follow.
fn resize(ui: &FitViewUnit, width: f32, height: f32) {
    pleochroma_cut_ui_units::resize!(ui, width, height);
    pump(0);
}

/// The name of design `number` of [`layout_of`] as the legend and its menu say it.
fn design_name(number: usize) -> String {
    format!("1 \u{00D7} Portuguese Round Brilliant {number}")
}

/// Makes one result with `count` designs the shown layout.
fn layout_of(ui: &FitViewUnit, count: usize, short_names: &[&str]) {
    let groups: Vec<RoughPlanStoneGroup> = (1..=count)
        .map(|number| RoughPlanStoneGroup {
            name: format!("Portuguese Round Brilliant {number}").into(),
            short_name: short_names.get(number - 1).copied().unwrap_or_default().into(),
            count: 1,
            ..RoughPlanStoneGroup::default()
        })
        .collect();
    let model = ui.global::<RoughPlanModel>();
    model.set_results(ModelRc::new(VecModel::from(vec![RoughPlanResult {
        groups: ModelRc::new(VecModel::from(groups)),
        ..RoughPlanResult::default()
    }])));
    model.set_view_mode(1);
    model.set_selected_result(0);
    pump(0);
}

/// How many of the `count` designs have their entry in the legend.
fn entries_shown(ui: &FitViewUnit, count: usize) -> usize {
    (1..=count)
        .filter(|&number| exists(ui, &format!("Highlight {}", design_name(number))))
        .count()
}

fn right_edge(element: &pleochroma_cut_ui_units::ElementHandle) -> f32 {
    element.absolute_position().x + element.size().width
}

#[test]
fn the_layer_switches_stay_in_the_bar_with_many_designs() {
    on_ui_thread(|| {
        let ui = unit();
        for width in [600.0, 900.0, 1300.0] {
            resize(&ui, width, 600.0);
            for count in [1, 2, 5, 12, 99] {
                layout_of(&ui, count, &[]);
                let bar = right_edge(&find_id(&ui, "FitView::bottom_bar"));
                let stones = right_edge(&find(&ui, AccessibleRole::Checkbox, "Stones"));
                assert!(
                    stones <= bar - 5.5,
                    "{width} {count}: {stones} beyond {bar}"
                );
                let shown = entries_shown(&ui, count);
                assert!((1..=count).contains(&shown), "{width} {count}: {shown}");
                if shown < count {
                    let more = format!("+{} More Designs", count - shown);
                    assert!(exists(&ui, &more), "{width} {count}: {more}");
                } else {
                    assert!(!exists_id(&ui, "FitView::more"), "{width} {count}");
                }
            }
        }
    });
}

#[test]
fn a_few_designs_show_in_full() {
    on_ui_thread(|| {
        let ui = unit();
        resize(&ui, 1300.0, 600.0);
        layout_of(&ui, 2, &["Oval", "Pear"]);
        assert_eq!(entries_shown(&ui, 2), 2);
        assert!(!exists_id(&ui, "FitView::more"));
        for (number, text) in [(1, "1 Oval"), (2, "1 Pear")] {
            let entry = find(
                &ui,
                AccessibleRole::Button,
                &format!("Highlight {}", design_name(number)),
            );
            let full = f32::mul_add(f32::from(u8::try_from(text.len()).expect("short")), 12.0, 32.0);
            let width = entry.size().width;
            assert!((width - full).abs() < 0.5, "{width}, expected {full}");
        }

        let room = find_id(&ui, "FitView::bottom_bar").size().width
            - find_id(&ui, "FitView::layers").size().width
            - 34.0;
        let count = (2..40)
            .find(|&count| {
                layout_of(&ui, count, &[]);
                exists_id(&ui, "FitView::more")
            })
            .expect("a layout that does not fit");
        let expected = (room / 76.0).floor() + 1.0;
        let fitting = ((room - 64.0) / 76.0).floor();
        assert!((f32::from(u8::try_from(count).expect("small")) - expected).abs() < 0.5);
        let shown = entries_shown(&ui, count);
        assert!((f32::from(u8::try_from(shown).expect("small")) - fitting).abs() < 0.5);
    });
}

#[test]
fn the_other_designs_are_picked_from_the_menu() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<RoughPlanModel>();
        let picked = Calls::<i32>::default();
        model.on_legend_picked(picked.sink());
        answer_steps(&ui);
        resize(&ui, 600.0, 600.0);
        layout_of(&ui, 12, &[]);
        model.set_selected_result(0);
        model.set_selected_group(11);
        pump(0);

        for _ in 0..20 {
            if holds_focus(&ui, "FitView::more") {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(holds_focus(&ui, "FitView::more"), "{:?}", focus_path(&ui));
        keys(&ui, "Space");
        pump(0);
        for number in 1..=12 {
            let entry = find(&ui, AccessibleRole::Button, &design_name(number));
            assert_eq!(entry.accessible_checked(), Some(number == 12), "{number}");
        }
        keys(&ui, "End");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(picked.take(), [11]);
        assert!(!exists(&ui, &design_name(12)), "the menu is closed");

        pump(600);
        click(&find(
            &ui,
            AccessibleRole::Button,
            &format!("Highlight {}", design_name(1)),
        ));
        assert_eq!(picked.take(), [0]);
    });
}

/// What a row of `count` entries shows in `room`, and how wide each entry may be.
struct Row {
    count: i32,
    room: f32,
    shown: i32,
    each: f32,
}

#[test]
fn a_row_shows_what_fits_and_at_least_one() {
    on_ui_thread(|| {
        let ui = unit();
        let row = ui.global::<OverflowRow>();
        let case = |count, room, shown, each| Row {
            count,
            room,
            shown,
            each,
        };
        for Row {
            count,
            room,
            shown,
            each,
        } in [
            case(3, 228.0, 3, 76.0),
            case(3, 227.0, 2, 81.5),
            case(12, 368.0, 4, 76.0),
            case(12, 100.0, 1, 36.0),
            case(12, 0.0, 1, 0.0),
            case(0, 300.0, 0, 300.0),
            case(1, 40.0, 1, 40.0),
            case(99, 998.0, 12, 77.83),
        ] {
            let fitting = row.invoke_shown(count, room, 76.0, 64.0);
            assert_eq!(fitting, shown, "{count} in {room}");
            let width = row.invoke_each(fitting, count, room, 64.0);
            assert!((width - each).abs() < 0.01, "{count} in {room}: {width}");
        }
    });
}

#[test]
fn only_a_block_is_offered_an_edge_cut() {
    const WIDE: &str = "Drag to orbit \u{00B7} scroll to zoom \u{00B7} click an edge to cut it";
    const NARROW: &str = "Click an edge to cut it \u{00B7} drag to orbit";
    const PLAIN: &str = "Drag to orbit \u{00B7} scroll to zoom";
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<RoughPlanModel>();
        model.set_view_mode(0);
        model.set_scan_verdict(-1);
        for (kind, width, text) in [
            (0, 1000.0, WIDE),
            (0, 500.0, NARROW),
            (1, 1000.0, PLAIN),
            (1, 500.0, PLAIN),
            (2, 1000.0, PLAIN),
            (2, 500.0, PLAIN),
            (3, 1000.0, PLAIN),
            (3, 500.0, PLAIN),
        ] {
            model.set_base_kind(kind);
            resize(&ui, width, 600.0);
            assert!(exists(&ui, text), "{kind} {width}");
        }
        model.set_base_kind(0);
        model.set_view_hint("Edge Top-Front".into());
        pump(0);
        assert!(exists(&ui, "Edge Top-Front"));
        model.set_view_hint("".into());
        model.set_view_mode(1);
        for (width, text) in [
            (
                1000.0,
                "Drag to orbit \u{00B7} scroll to zoom \u{00B7} hover stones for details",
            ),
            (500.0, "Drag to orbit \u{00B7} hover stones for details"),
        ] {
            resize(&ui, width, 600.0);
            assert!(exists(&ui, text), "layout {width}");
        }
    });
}

#[test]
fn the_answer_to_a_click_is_seen_in_the_card_and_in_the_view() {
    const MISSED: &str = "The click missed the rough. Click on the rough itself.";
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<RoughPlanModel>();
        let answer = format!("{MISSED} Escape cancels.");
        model.set_axis_note(MISSED.into());
        for (pick, level, label) in [
            (2, 2, answer.as_str()),
            (2, 0, "Click the first end of an edge. Escape cancels."),
            (3, 0, "Click the second end of the edge. Escape cancels."),
            (1, 0, "Click a face. Escape cancels."),
        ] {
            model.set_axis_pick(pick);
            model.set_axis_note_level(level);
            pump(0);
            assert!(exists(&ui, label), "{pick} {level}");
        }
        model.set_axis_pick(0);
        model.set_axis_note_level(3);
        pump(0);
        assert!(!exists_id(&ui, "FitView::banner"));

        model.set_face_from_view_armed(true);
        model.set_axis_note_level(2);
        pump(0);
        assert!(exists(&ui, "Click a face. Escape cancels."));
        model.set_face_from_view_armed(false);

        model.set_axis_pick(2);
        resize(&ui, 400.0, 600.0);
        let banner = find_id(&ui, "FitView::banner");
        let width = banner.size().width;
        let left = banner.absolute_position().x;
        assert!((width - 376.0).abs() < 0.5, "{width}");
        assert!((left - 12.0).abs() < 0.5, "{left}");
    });
}

#[test]
fn the_view_and_plan_say_that_a_scan_is_read() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<RoughPlanModel>();
        model.set_mesh_busy(true);
        model.set_scan_reading(true);
        model.set_base_kind(0);
        pump(0);
        assert!(exists(&ui, "Reading the scan..."));
        model.set_scan_reading(false);
        model.set_base_kind(3);
        pump(0);
        assert!(!exists(&ui, "Reading the scan..."));
    });
}

#[test]
fn the_scan_key_is_drawn_from_the_model() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<RoughPlanModel>();
        let key = |shown: bool| {
            pump(0);
            for text in ["Repaired", "Crossing", "Outline used"] {
                assert_eq!(exists(&ui, text), shown, "{text}");
            }
        };
        model.set_view_mode(0);
        model.set_base_kind(3);
        model.set_scan_verdict(0);
        key(true);
        model.set_narrow(true);
        key(false);
        model.set_narrow(false);
        model.set_mesh_busy(true);
        key(false);
        model.set_mesh_busy(false);
        model.set_base_kind(0);
        key(false);
    });
}

#[test]
fn the_layout_switch_shows_the_layout_looked_at_last() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<RoughPlanModel>();
        let selected = Calls::<i32>::default();
        model.on_select_result(selected.sink());
        let segment = |label: &str| find(&ui, AccessibleRole::RadioButton, label);
        let press = |label: &str| {
            click(&segment(label));
            pump(600);
        };
        let layouts = |count: usize| {
            let rows: Vec<RoughPlanResult> = std::iter::repeat_with(RoughPlanResult::default)
                .take(count)
                .collect();
            model.set_results(ModelRc::new(VecModel::from(rows)));
            pump(0);
        };

        assert_eq!(segment("Layout").accessible_enabled(), Some(false));
        press("Layout");
        assert_eq!(selected.take(), [] as [i32; 0]);

        layouts(3);
        assert_eq!(segment("Layout #1").accessible_enabled(), Some(true));
        press("Layout #1");
        assert_eq!(selected.take(), [0]);

        model.set_selected_result(2);
        pump(0);
        press("Rough");
        model.set_selected_result(-1);
        pump(0);
        press("Layout #3");
        assert_eq!(selected.take(), [-1, 2]);

        // The remembered layout does not exist any more.
        layouts(1);
        press("Layout #3");
        assert_eq!(selected.take(), [0]);
    });
}

/// The second segment is called what it reads.
#[test]
fn the_corrected_names_are_spoken() {
    on_ui_thread(|| {
        let ui = unit();
        let model = ui.global::<RoughPlanModel>();
        assert!(exists(&ui, "Layout"));
        let rows: Vec<RoughPlanResult> = std::iter::repeat_with(RoughPlanResult::default)
            .take(3)
            .collect();
        model.set_results(ModelRc::new(VecModel::from(rows)));
        model.set_selected_result(2);
        pump(0);
        assert!(exists(&ui, "Layout #3"));
        assert!(!exists(&ui, "Result"));
    });
}
