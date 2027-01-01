//! The popups of the Rough Planner: Find the Axis, the scan card, a design card, the edge or
//! corner of a cut and the note about the numbers.

use pleochroma_cut_ui_units::{
    AccessibleRole, AxisPanelUnit, Calls, CutListUnit, ResultsColumnUnit, RoughCutRow,
    RoughPlanModel, RoughPlanResult, RoughPlanStoneGroup, RoughUi, ScanCardUnit, Zoning, click,
    exists, find, find_id, focus_path, holds_focus, keys, on_ui_thread, pump,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

use crate::keyboard_step::answer_steps;

/// Tabs until the element `id` holds the keyboard, at most `presses` times.
fn tab_to<C: ComponentHandle>(ui: &C, id: &str, presses: usize) {
    for _ in 0..presses {
        if holds_focus(ui, id) {
            break;
        }
        keys(ui, "Tab");
    }
    assert!(holds_focus(ui, id), "{id}: {:?}", focus_path(ui));
}

/// The names on the focus path, to see which kind of element holds the keyboard.
fn holds_kind<C: ComponentHandle>(ui: &C, kind: &str) -> bool {
    focus_path(ui).iter().any(|name| name.starts_with(kind))
}

fn described(element: &pleochroma_cut_ui_units::ElementHandle) -> String {
    element
        .accessible_description()
        .map_or_default(|text| text.to_string())
}

fn texts(names: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        names
            .iter()
            .map(|&name| SharedString::from(name))
            .collect::<Vec<_>>(),
    ))
}

/// The crystal axis step with a set axis and an accepted color zone.
fn axis_unit() -> AxisPanelUnit {
    let ui = AxisPanelUnit::new().expect("the unit is built");
    answer_steps(&ui);
    let model = ui.global::<RoughPlanModel>();
    model.set_axis_set(true);
    model.set_axis_zones_possible(true);
    pump(0);
    ui
}

#[test]
fn a_pick_from_the_axis_menu_leaves_the_keyboard_alive() {
    on_ui_thread(|| {
        let ui = axis_unit();
        let picked = Calls::default();
        ui.global::<RoughPlanModel>()
            .on_axis_pick_start(picked.sink());
        let escaped = Calls::<()>::default();
        let sink = escaped.sink();
        ui.on_escaped(move || sink(()));

        tab_to(&ui, "AxisPanel::find_button", 12);
        keys(&ui, "Space");
        pump(0);
        assert!(holds_kind(&ui, "KitMenuItem"), "{:?}", focus_path(&ui));
        keys(&ui, "Return");
        assert_eq!(picked.take(), [1]);
        pump(150);
        assert!(!exists(&ui, "Align to Edge"));
        keys(&ui, "Escape");
        assert_eq!(escaped.take().len(), 1);

        keys(&ui, "Space");
        pump(0);
        keys(&ui, "Escape");
        pump(0);
        assert!(
            holds_focus(&ui, "AxisPanel::find_button"),
            "{:?}",
            focus_path(&ui)
        );
        assert!(escaped.take().is_empty(), "that Escape closed the menu");
    });
}

#[test]
fn the_entries_of_find_the_axis_call_their_way() {
    on_ui_thread(|| {
        let ui = axis_unit();
        let model = ui.global::<RoughPlanModel>();
        let picked = Calls::default();
        model.on_axis_pick_start(picked.sink());
        let fitted = Calls::<()>::default();
        let sink = fitted.sink();
        model.on_axis_fit_length(move || sink(()));
        let zoned = Calls::<()>::default();
        let sink = zoned.sink();
        model.on_axis_from_zones(move || sink(()));

        let open = || {
            click(&find(&ui, AccessibleRole::Button, "Find the Axis"));
            pump(0);
        };
        for entry in [
            "Align to Face",
            "Align to Edge",
            "Fit to Crystal Length",
            "From Color Zones",
        ] {
            open();
            click(&find(&ui, AccessibleRole::Button, entry));
            pump(600);
            assert!(!exists(&ui, "Align to Face"), "{entry}");
        }
        assert_eq!(picked.take(), [1, 2]);
        assert_eq!(fitted.take().len(), 1);
        assert_eq!(zoned.take().len(), 1);

        model.set_axis_zones_possible(false);
        open();
        let entry = find(&ui, AccessibleRole::Button, "From Color Zones");
        assert_eq!(entry.accessible_enabled(), Some(false));
        assert_eq!(
            described(&entry),
            "Needs an accepted color zone that runs along the crystal (a cylinder or prism around \
             its axis) in Rough Color."
        );
        click(&entry);
        assert_eq!(zoned.take(), [] as [(); 0]);
        keys(&ui, "Escape");

        model.set_axis_zones_possible(true);
        pump(600);
        open();
        assert_eq!(
            described(&find(&ui, AccessibleRole::Button, "From Color Zones")),
            "Set the crystal axis along the axis of the color zone you accepted in Rough Color."
        );
    });
}

#[test]
fn the_scan_menu_replaces_and_reads_again() {
    on_ui_thread(|| {
        let ui = ScanCardUnit::new().expect("the unit is built");
        answer_steps(&ui);
        let model = ui.global::<RoughPlanModel>();
        model.set_mesh_units(texts(&["mm", "cm", "m"]));
        model.set_scan_verdict(0);
        model.set_base_kind(3);
        model.set_scan_can_reread(true);
        model.set_mesh_unit_index(2);
        let imported = Calls::<()>::default();
        let sink = imported.sink();
        model.on_import_obj(move || sink(()));
        let read = Calls::default();
        model.on_rescan_units(read.sink());
        pump(0);

        for entry in ["Replace Scan...", "Re-read"] {
            click(&find(&ui, AccessibleRole::Button, "Scan Menu"));
            pump(0);
            click(&find(&ui, AccessibleRole::Button, entry));
            pump(600);
        }
        assert_eq!(imported.take().len(), 1);
        assert_eq!(read.take(), [2]);

        model.set_running(true);
        pump(0);
        let more = find(&ui, AccessibleRole::Button, "Scan Menu");
        assert_eq!(more.accessible_enabled(), Some(false));
        click(&more);
        pump(0);
        assert!(!exists(&ui, "Re-read"));
    });
}

const UNIT_BOX: &str = "Unit of the Numbers in a Mesh File";

/// Puts the keyboard on the unit box.
fn tab_to_unit_box(ui: &ScanCardUnit) {
    for _ in 0..8 {
        if holds_kind(ui, "KitCombo") {
            break;
        }
        keys(ui, "Tab");
    }
    assert!(holds_kind(ui, "KitCombo"), "{:?}", focus_path(ui));
}

/// One state of the scan card and what it shows.
struct CardState {
    base_kind: i32,
    reading: bool,
    file: &'static str,
    refusal: &'static str,
    title: &'static str,
    line: &'static str,
    button: bool,
    /// The pick of the next unit reads the file again.
    reads: bool,
}

fn card_states() -> [CardState; 5] {
    const CHOOSE: &str = "Choose an OBJ, STL or PLY file.";
    let state = |base_kind, file, refusal, title, line, button, reads| CardState {
        base_kind,
        reading: false,
        file,
        refusal,
        title,
        line,
        button,
        reads,
    };
    [
        CardState {
            reading: true,
            ..state(
                0,
                "",
                "",
                "Reading the scan...",
                "Reading the mesh file...",
                false,
                false,
            )
        },
        state(
            0,
            "",
            "The mesh is only 0.034 mm across.",
            "No scan chosen yet",
            CHOOSE,
            true,
            true,
        ),
        state(0, "", "", "No scan chosen yet", CHOOSE, true, false),
        state(3, "cube.obj", "", "cube.obj", "12 triangles", false, true),
        state(
            3,
            "",
            "",
            "Scan saved with the plan",
            "12 triangles",
            false,
            false,
        ),
    ]
}

#[test]
fn the_scan_card_says_what_it_waits_for() {
    on_ui_thread(|| {
        for (row, state) in card_states().into_iter().enumerate() {
            let ui = ScanCardUnit::new().expect("the unit is built");
            answer_steps(&ui);
            let model = ui.global::<RoughPlanModel>();
            model.set_mesh_units(texts(&["mm", "cm", "m"]));
            model.set_base_kind(state.base_kind);
            model.set_scan_reading(state.reading);
            model.set_mesh_busy(state.reading);
            if state.reading {
                model.set_mesh_busy_text("Reading the mesh file...".into());
            }
            model.set_scan_file(state.file.into());
            model.set_scan_stats("12 triangles".into());
            model.set_scan_refusal_text(state.refusal.into());
            model.set_scan_can_reread(state.reads);
            let imported = Calls::<()>::default();
            let sink = imported.sink();
            model.on_import_obj(move || sink(()));
            let read = Calls::default();
            model.on_rescan_units(read.sink());
            pump(0);

            assert!(exists(&ui, state.title), "{row}: {}", state.title);
            assert!(exists(&ui, state.line), "{row}: {}", state.line);
            assert_eq!(exists(&ui, "Choose File..."), state.button, "{row}");
            assert_eq!(exists(&ui, UNIT_BOX), !state.reading, "{row}");
            if row == 1 {
                click(&find(&ui, AccessibleRole::Button, "Choose File..."));
                pump(600);
                assert_eq!(imported.take().len(), 1);
                // The pointer still rests on the button and its tooltip is open. With nothing
                // holding the keyboard, Tab would start inside the tooltip.
                ui.window()
                    .dispatch_event(slint::platform::WindowEvent::PointerExited);
                pump(0);
            }
            if state.reading {
                continue;
            }
            model.set_mesh_unit_index(1);
            pump(0);
            tab_to_unit_box(&ui);
            keys(&ui, "Down");
            let wanted: &[i32] = if state.reads { &[2] } else { &[] };
            assert_eq!(read.take(), wanted, "{row}");
        }
    });
}

#[test]
fn file_units_only_sets_the_unit_for_a_saved_scan() {
    const READS: &str = "The unit the numbers in the file are in. The planner scales them to \
                         millimeters. Changing it reads the same file again.";
    const KEEPS: &str = "The unit of the numbers in an inclusion's mesh file. The file of this \
                         scan is not kept, so the scan itself is not read again.";
    const NOT_KEPT: &str = "The file of this scan is not kept. Choose Replace Scan to read one.";
    on_ui_thread(|| {
        let ui = ScanCardUnit::new().expect("the unit is built");
        answer_steps(&ui);
        let model = ui.global::<RoughPlanModel>();
        model.set_mesh_units(texts(&["mm", "cm", "m"]));
        model.set_base_kind(3);
        model.set_scan_verdict(0);
        let read = Calls::default();
        model.on_rescan_units(read.sink());
        pump(0);
        let hint = || described(&find(&ui, AccessibleRole::Combobox, UNIT_BOX));

        for (can_reread, wanted_hint) in [(false, KEEPS), (true, READS)] {
            model.set_scan_can_reread(can_reread);
            model.set_mesh_unit_index(0);
            pump(600);
            assert_eq!(hint(), wanted_hint);
            tab_to_unit_box(&ui);
            keys(&ui, "Down");
            assert_eq!(model.get_mesh_unit_index(), 1);
            let wanted: &[i32] = if can_reread { &[1] } else { &[] };
            assert_eq!(read.take(), wanted);

            click(&find(&ui, AccessibleRole::Button, "Scan Menu"));
            pump(0);
            let again = find(&ui, AccessibleRole::Button, "Re-read");
            assert_eq!(again.accessible_enabled(), Some(can_reread));
            if !can_reread {
                assert_eq!(described(&again), NOT_KEPT);
            }
            keys(&ui, "Escape");
            pump(600);
        }

        model.set_base_kind(0);
        model.set_scan_verdict(-1);
        model.set_scan_can_reread(false);
        pump(0);
        assert_eq!(hint(), READS);
    });
}

fn design(entry_id: i32, name: &str) -> RoughPlanStoneGroup {
    RoughPlanStoneGroup {
        entry_id,
        name: name.into(),
        linkable: true,
        ..RoughPlanStoneGroup::default()
    }
}

/// The Layouts column with one selected layout of the given designs, and the rows of those.
fn layout(
    designs: Vec<RoughPlanStoneGroup>,
) -> (ResultsColumnUnit, Rc<VecModel<RoughPlanStoneGroup>>) {
    let ui = ResultsColumnUnit::new().expect("the unit is built");
    answer_steps(&ui);
    let groups = Rc::new(VecModel::from(designs));
    let model = ui.global::<RoughPlanModel>();
    model.set_results(ModelRc::new(VecModel::from(vec![RoughPlanResult {
        groups: ModelRc::from(Rc::clone(&groups)),
        ..RoughPlanResult::default()
    }])));
    model.set_selected_result(0);
    model.set_selected_group(0);
    model.set_links_enabled(true);
    pump(0);
    (ui, groups)
}

fn open_design_menu(ui: &ResultsColumnUnit, design: &str) {
    click(&find(
        ui,
        AccessibleRole::Button,
        &format!("Menu of {design}"),
    ));
    pump(0);
}

#[test]
fn the_design_menu_selects_once_and_follows_its_design() {
    on_ui_thread(|| {
        let (ui, groups) = layout(vec![design(1, "Barion Oval"), design(2, "Emerald")]);
        let model = ui.global::<RoughPlanModel>();
        ui.global::<Zoning>().set_colour_available(true);
        let selected = Calls::default();
        let sink = selected.sink();
        model.on_select_group(move |result, group| sink((result, group)));

        model.set_selected_group(1);
        pump(0);
        open_design_menu(&ui, "Emerald");
        assert!(selected.take().is_empty(), "the design is selected already");
        keys(&ui, "Escape");

        let out = RoughPlanStoneGroup {
            excluded: true,
            ..design(2, "Emerald")
        };
        groups.set_row_data(1, out);
        ui.global::<Zoning>().set_colour_available(false);
        pump(600);
        open_design_menu(&ui, "Emerald");
        assert_eq!(
            find_id(&ui, "DesignCard::toggle_entry")
                .accessible_label()
                .map_or_default(|text| text.to_string()),
            "Include in Planner: Emerald"
        );
        assert!(!exists(&ui, "Use Color: Emerald"));
    });
}

#[test]
fn the_design_menu_acts_on_the_design_it_was_opened_for() {
    on_ui_thread(|| {
        let first = vec![design(1, "Barion Oval"), design(2, "Emerald")];
        let (ui, groups) = layout(first.clone());
        let model = ui.global::<RoughPlanModel>();
        ui.global::<Zoning>().set_colour_available(true);
        let selected = Calls::default();
        let sink = selected.sink();
        let weak = ui.as_weak();
        model.on_select_group(move |result, group| {
            // The design is selected before the menu takes its copy and shows.
            let copied = weak
                .upgrade()
                .map(|ui| ui.global::<RoughUi>().get_menu_design_index());
            sink((result, group, copied));
        });
        let opened = Calls::default();
        let sink = opened.sink();
        model.on_open_in_editor(move |result, group| sink((result, group)));
        let shown = Calls::default();
        model.on_select_design(shown.sink());
        let excluded = Calls::default();
        model.on_toggle_exclude(excluded.sink());
        let adopted = Calls::default();
        let sink = adopted.sink();
        ui.global::<Zoning>()
            .on_adopt_colour(move |result, group| sink((result, group)));

        for (round, id) in [
            "DesignCard::open_entry",
            "DesignCard::show_entry",
            "DesignCard::toggle_entry",
            "DesignCard::color_entry",
        ]
        .into_iter()
        .enumerate()
        {
            for (row, group) in first.iter().enumerate() {
                groups.set_row_data(row, group.clone());
            }
            ui.global::<RoughUi>().set_menu_design_index(-1);
            pump(600);
            open_design_menu(&ui, "Emerald");
            groups.set_row_data(1, design(5, "Trillion"));
            pump(0);
            click(&find_id(&ui, id));
            pump(600);
            if round == 0 {
                assert_eq!(selected.take(), [(0, 1, Some(-1))]);
            } else {
                selected.clear();
            }
        }
        assert_eq!(opened.take(), [(0, 1)]);
        assert_eq!(shown.take(), [2]);
        assert_eq!(excluded.take(), [2]);
        assert_eq!(adopted.take(), [(0, 1)]);
    });
}

#[test]
fn a_greyed_entry_of_the_design_menu_says_why() {
    const USE: &str = "Open this design in the editor with the piece of rough this stone comes \
                       from as its preform, at the stone's real size.";
    const SHOW: &str = "Select this design in the library list.";
    const BUSY: &str = "Not while a plan is running.";
    const LOCAL: &str = "Switch to the local library first: this needs the design in the library.";
    on_ui_thread(|| {
        let (ui, groups) = layout(vec![design(1, "Barion Oval"), design(2, "Emerald")]);
        let model = ui.global::<RoughPlanModel>();
        model.set_selected_group(1);
        let opened = Calls::default();
        let sink = opened.sink();
        model.on_open_in_editor(move |result, group| sink((result, group)));
        let shown = Calls::default();
        model.on_select_design(shown.sink());

        for (links, linkable, running, open, open_on, show, show_on) in [
            (true, true, false, USE, true, SHOW, true),
            (true, true, true, BUSY, false, SHOW, true),
            (false, true, true, LOCAL, false, LOCAL, false),
            (true, false, false, LOCAL, false, LOCAL, false),
        ] {
            groups.set_row_data(
                1,
                RoughPlanStoneGroup {
                    linkable,
                    ..design(2, "Emerald")
                },
            );
            model.set_links_enabled(links);
            model.set_running(running);
            pump(600);
            open_design_menu(&ui, "Emerald");
            for (id, text, on) in [
                ("DesignCard::open_entry", open, open_on),
                ("DesignCard::show_entry", show, show_on),
            ] {
                let entry = find_id(&ui, id);
                assert_eq!(described(&entry), text, "{links} {linkable} {running}");
                assert_eq!(entry.accessible_enabled(), Some(on), "{id}");
                if !on {
                    click(&entry);
                    pump(0);
                }
            }
            assert!(opened.take().is_empty() && shown.take().is_empty());
            keys(&ui, "Escape");
        }

        model.set_running(false);
        for (entry_id, on) in [(-1, false), (7, true)] {
            model.set_design_rule_entry(entry_id);
            pump(600);
            open_design_menu(&ui, "Emerald");
            let rule = find_id(&ui, "DesignCard::rule_entry");
            assert_eq!(rule.accessible_enabled(), Some(on), "{entry_id}");
            click(&rule);
            pump(0);
            let open_for = if on { entry_id } else { -1 };
            assert_eq!(ui.global::<RoughUi>().get_design_rule_id(), open_for);
            if !on {
                keys(&ui, "Escape");
            }
        }
    });
}

#[test]
fn another_edge_is_chosen_for_the_cut_the_menu_hangs_from() {
    on_ui_thread(|| {
        let ui = CutListUnit::new().expect("the unit is built");
        answer_steps(&ui);
        let model = ui.global::<RoughPlanModel>();
        let row = |kind: i32, face_index: i32| RoughCutRow {
            kind,
            face_index,
            ..RoughCutRow::default()
        };
        model.set_cuts(ModelRc::new(VecModel::from(vec![
            row(0, 1),
            row(1, 0),
            row(2, -1),
        ])));
        model.set_edge_options(texts(&["Top-Front", "Top-Back", "Top-Left"]));
        model.set_corner_options(texts(&["Top-Front-Left", "Top-Front-Right"]));
        let chosen = Calls::default();
        let sink = chosen.sink();
        model.on_cut_faces_changed(move |cut, face| sink((cut, face)));
        pump(0);

        tab_to(&ui, "CutRowItem::press", 12);
        keys(&ui, "Space");
        pump(0);
        for (name, checked) in [
            ("Top-Front", false),
            ("Top-Back", true),
            ("Top-Left", false),
        ] {
            let entry = find(&ui, AccessibleRole::Button, name);
            assert_eq!(entry.accessible_checked(), Some(checked), "{name}");
        }
        keys(&ui, "Down");
        keys(&ui, "Down");
        keys(&ui, "Return");
        pump(0);
        assert_eq!(chosen.take(), [(0, 2)]);
        assert_eq!(model.get_selected_cut(), 0);
        assert_eq!(ui.global::<RoughUi>().get_menu_cut(), 0);

        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Corner of the Cut"));
        pump(0);
        assert!(!exists(&ui, "Top-Left"));
        click(&find(&ui, AccessibleRole::Button, "Top-Front-Right"));
        pump(600);
        assert_eq!(chosen.take(), [(1, 1)]);
        assert_eq!(model.get_selected_cut(), 1);

        model.set_running(true);
        pump(0);
        let name = find(&ui, AccessibleRole::Button, "Edge of the Cut");
        assert_eq!(name.accessible_enabled(), Some(false));
        assert_eq!(described(&name), "Not while a plan is running.");
        click(&name);
        pump(0);
        assert!(!exists(&ui, "Top-Front"));
    });
}

const NOTE: &str = "About These Numbers";

#[test]
fn the_note_about_the_numbers_opens_from_the_keyboard() {
    on_ui_thread(|| {
        let (ui, _groups) = layout(vec![design(1, "Barion Oval")]);
        let model = ui.global::<RoughPlanModel>();
        let fits = |info: &str| {
            let popover = find(&ui, AccessibleRole::Groupbox, NOTE);
            let text = find(&ui, AccessibleRole::Text, info);
            let bottom = |e: &pleochroma_cut_ui_units::ElementHandle| {
                e.absolute_position().y + e.size().height
            };
            assert!(bottom(&text) <= bottom(&popover), "{info}");
        };

        tab_to(&ui, "ResultsColumn::info", 30);
        let info = described(&find(&ui, AccessibleRole::Button, NOTE));
        assert!(
            info.starts_with("Estimate after your kerf and allowance."),
            "{info}"
        );
        keys(&ui, "Space");
        pump(0);
        assert!(holds_kind(&ui, "KitPopover"), "{:?}", focus_path(&ui));
        fits(&info);
        keys(&ui, "Escape");
        pump(0);
        assert!(!exists(&ui, &info), "the note is closed");
        assert!(
            holds_focus(&ui, "ResultsColumn::info"),
            "{:?}",
            focus_path(&ui)
        );

        model.set_skipped_count(2);
        model.set_links_enabled(false);
        pump(600);
        let button = find(&ui, AccessibleRole::Button, NOTE);
        let longest = described(&button);
        click(&button);
        pump(0);
        fits(&longest);
    });
}

#[test]
fn the_note_names_what_was_left_out() {
    on_ui_thread(|| {
        let (ui, _groups) = layout(vec![design(1, "Barion Oval")]);
        let model = ui.global::<RoughPlanModel>();
        let info = |skipped: i32, links: bool| {
            model.set_skipped_count(skipped);
            model.set_links_enabled(links);
            pump(0);
            described(&find(&ui, AccessibleRole::Button, NOTE))
        };

        assert!(!info(0, true).contains("skipped"));
        assert!(info(1, true).contains("1 design skipped: no usable design file."));
        assert!(info(2, true).contains("2 designs skipped: no usable design file."));
        assert!(
            info(0, false)
                .contains("Switch to the local library to open designs from these layouts.")
        );

        model.set_results(ModelRc::new(VecModel::from(
            Vec::<RoughPlanResult>::new(),
        )));
        pump(0);
        assert!(!exists(&ui, NOTE));
    });
}

#[test]
fn the_planner_menus_move_with_the_arrow_keys() {
    on_ui_thread(|| {
        let (ui, _groups) = layout(vec![design(1, "Barion Oval")]);
        let model = ui.global::<RoughPlanModel>();
        ui.global::<Zoning>().set_colour_available(false);
        model.set_running(true);
        model.set_design_rule_entry(1);
        let called = Calls::<()>::default();
        let sink = called.sink();
        model.on_open_in_editor(move |_, _| sink(()));
        let sink = called.sink();
        model.on_select_design(move |_| sink(()));
        let sink = called.sink();
        model.on_toggle_exclude(move |_| sink(()));
        pump(0);

        tab_to(&ui, "DesignCard::more", 40);
        keys(&ui, "Space");
        pump(0);
        assert!(
            holds_focus(&ui, "DesignCard::show_entry"),
            "{:?}",
            focus_path(&ui)
        );
        for key in ["Down", "End"] {
            keys(&ui, key);
            assert!(
                holds_focus(&ui, "DesignCard::rule_entry"),
                "{key}: {:?}",
                focus_path(&ui)
            );
        }
        keys(&ui, "Tab");
        pump(0);
        assert!(!exists(&ui, "Open in Editor: Barion Oval"));
        assert_eq!(called.take(), [] as [(); 0]);
        assert_eq!(ui.global::<RoughUi>().get_design_rule_id(), -1);
    });
}
