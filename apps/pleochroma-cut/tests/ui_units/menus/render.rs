//! The color control of the render view, the rig gallery and the side panel's look tabs.

use pleochroma_cut_ui_units::{
    AccessibleRole, BodyColorEditorModel, Calls, ColorEditorHost, EditorModel, ElementHandle,
    LightingRigRow, ParametersModel, ParametersPanelUnit, PreferencesModel, RenderColorControlUnit,
    RigGalleryUnit, SettingsModel, ViewportModel, Zoning, click, click_at, element_holds_keyboard,
    exists, find, find_id, focus_path, keys, on_ui_thread, pump, wheel,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use uiprobe::ElementRoot;

/// Three rigs: two lit models and one studio rig.
fn three_rigs() -> ModelRc<LightingRigRow> {
    let rig = |name: &str, group: i32| LightingRigRow {
        full_name: name.into(),
        short_name: name.into(),
        blurb: format!("About {name}.").into(),
        group,
        ..Default::default()
    };
    ModelRc::new(VecModel::from(vec![
        rig("First Rig", 0),
        rig("Second Rig", 0),
        rig("Third Rig", 1),
    ]))
}

#[test]
fn the_rows_of_the_rig_gallery_show_their_whole_line() {
    on_ui_thread(|| {
        let ui = RigGalleryUnit::new().expect("the unit is built");
        let viewport = ui.global::<ViewportModel>();
        viewport.set_lighting_rigs(three_rigs());
        viewport.set_selected_lighting_index(1);
        let picked = Calls::default();
        ui.on_picked(picked.sink());
        pump(0);

        for (name, chosen) in [("First Rig", false), ("Second Rig", true), ("Third Rig", false)] {
            let row = find(&ui, AccessibleRole::RadioButton, name);
            assert_eq!(
                row.accessible_description().as_deref(),
                Some(format!("About {name}.").as_str())
            );
            assert_eq!(row.accessible_checked(), Some(chosen), "{name}");
        }
        assert!(exists(&ui, "LIT MODELS \u{b7} light from all around"));
        assert!(exists(&ui, "STUDIO \u{b7} pinpoint lights, as in product photos"));

        let mut first = Vec::new();
        for _ in 0..5 {
            keys(&ui, "Tab");
            keys(&ui, "Return");
            first = picked.take();
            if !first.is_empty() {
                break;
            }
        }
        assert_eq!(first, [0]);

        click(&find(&ui, AccessibleRole::RadioButton, "Third Rig"));
        assert_eq!(picked.take(), [2]);
        keys(&ui, "Return");
        assert_eq!(picked.take(), [2], "the click gives the row the keyboard");
    });
}

/// The panel on its Lighting tab with three rigs.
fn lighting_panel() -> ParametersPanelUnit {
    let ui = ParametersPanelUnit::new().expect("the unit is built");
    let viewport = ui.global::<ViewportModel>();
    viewport.set_lighting_rigs(three_rigs());
    viewport.set_selected_lighting_index(0);
    ui.global::<ParametersModel>().invoke_show_panel(2);
    pump(0);
    ui
}

fn button(ui: &ParametersPanelUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, label)
}

/// Whether the button `label` has the keyboard.
fn on(ui: &ParametersPanelUnit, label: &str) -> bool {
    element_holds_keyboard(ui, &button(ui, label))
}

fn tab_to(ui: &ParametersPanelUnit, label: &str) {
    let reached = (0..120).any(|_| {
        keys(ui, "Tab");
        on(ui, label)
    });
    assert!(reached, "Tab never reaches {label}");
}

fn gallery_open(ui: &ParametersPanelUnit) -> bool {
    exists(ui, "Close Lighting Rigs")
}

#[test]
fn the_rig_gallery_gives_the_keyboard_back() {
    on_ui_thread(|| {
        let ui = lighting_panel();
        let viewport = ui.global::<ViewportModel>();
        let changed = Calls::default();
        viewport.on_lighting_changed(changed.sink());
        let beside = Calls::<()>::default();
        let sink = beside.sink();
        ui.on_beside_pressed(move || sink(()));
        let open = || {
            keys(&ui, "Space");
            pump(0);
            assert!(gallery_open(&ui));
        };

        tab_to(&ui, "Lighting Rig");
        open();
        for _ in 0..40 {
            keys(&ui, "Tab");
            let path = focus_path(&ui);
            assert!(
                !path.iter().any(|name| name.starts_with("LightingTab")),
                "{path:?}"
            );
        }
        // The list ends above the footer, so the reset link stays in reach of the pointer.
        let footer = button(&ui, "Reset This Tab").absolute_position().y;
        assert!(footer >= 6.0 + (640.0 - 69.0), "{footer}");

        keys(&ui, "Escape");
        pump(600);
        assert!(!gallery_open(&ui));
        assert!(on(&ui, "Lighting Rig"), "{:?}", focus_path(&ui));

        open();
        keys(&ui, "Shift+Tab");
        keys(&ui, "Return");
        pump(600);
        assert_eq!(viewport.get_selected_lighting_index(), 2);
        assert_eq!(changed.take(), [2]);
        assert!(!gallery_open(&ui));
        assert!(on(&ui, "Lighting Rig"), "{:?}", focus_path(&ui));

        open();
        click(&button(&ui, "Close Lighting Rigs"));
        pump(600);
        assert!(!gallery_open(&ui));

        open();
        click(&button(&ui, "Beside"));
        pump(600);
        assert!(!gallery_open(&ui));
        assert_eq!(beside.take().len(), 0, "the press outside is swallowed");

        open();
        ui.global::<ParametersModel>().invoke_show_panel(1);
        pump(600);
        assert!(!gallery_open(&ui));
        assert_eq!(viewport.get_selected_lighting_index(), 2);
        assert_eq!(changed.take().len(), 0);
    });
}

#[test]
fn the_reset_question_is_answered_from_the_keyboard() {
    on_ui_thread(|| {
        let ui = lighting_panel();
        let lighting = Calls::<()>::default();
        let sink = lighting.sink();
        ui.global::<ViewportModel>()
            .on_reset_lighting_tab(move || sink(()));
        let tabs = Calls::default();
        ui.global::<ParametersModel>().on_reset_tab(tabs.sink());
        let escaped = Calls::<()>::default();
        let sink = escaped.sink();
        ui.on_escaped(move || sink(()));
        let press = |chord: &str| {
            keys(&ui, chord);
            pump(0);
            pump(0);
        };
        let asked = || exists(&ui, "Reset Lighting & Environment?");

        tab_to(&ui, "Reset This Tab");
        press("Space");
        assert!(asked());
        assert!(on(&ui, "Cancel"), "{:?}", focus_path(&ui));

        press("Escape");
        assert!(!asked());
        assert!(on(&ui, "Reset This Tab"), "{:?}", focus_path(&ui));
        assert_eq!(lighting.take().len(), 0);
        assert_eq!(escaped.take().len(), 0);

        press("Space");
        press("Shift+Tab");
        press("Space");
        assert_eq!(lighting.take().len(), 1);
        assert!(on(&ui, "Reset This Tab"), "{:?}", focus_path(&ui));

        press("Space");
        press("Return");
        assert_eq!(lighting.take().len(), 0);
        assert!(!asked());

        press("Escape");
        assert_eq!(escaped.take().len(), 1, "without a question Escape goes on");

        for (shown, tab) in [(1, 0), (3, 2)] {
            ui.global::<ParametersModel>().invoke_show_panel(shown);
            pump(0);
            click(&button(&ui, "Reset This Tab"));
            click(&button(&ui, "Confirm"));
            assert_eq!(tabs.take(), [tab]);
        }

        ui.global::<ParametersModel>().invoke_show_panel(2);
        pump(0);
        click(&button(&ui, "Reset This Tab"));
        assert!(asked());
        ui.global::<ParametersModel>().invoke_show_panel(1);
        pump(0);
        ui.global::<ParametersModel>().invoke_show_panel(2);
        pump(200);
        assert!(!asked());
        assert!(!on(&ui, "Reset This Tab"), "a tab that opens takes no keyboard");
    });
}

/// The look tabs: the tab to show, the component it draws, and whether the picture shows a
/// library design.
const LOOK_TABS: [(i32, &str, bool); 4] = [
    (1, "StoneTab", false),
    (2, "LightingTab", false),
    (3, "RenderOutputTab", false),
    (1, "StoneTab", true),
];

/// A short panel in the Advanced interface with an open design and every card of the tabs open.
fn short_panel() -> ParametersPanelUnit {
    let ui = ParametersPanelUnit::new().expect("the unit is built");
    ui.set_tall(480.0);
    ui.global::<PreferencesModel>().set_simple_mode(false);
    ui.global::<ParametersModel>().set_stone_folds(15);
    ui.global::<SettingsModel>().set_surface_glare_pct(50.0);
    let editor = ui.global::<EditorModel>();
    editor.set_enabled(true);
    editor.set_has_design(true);
    ui
}

/// Mounts the tab of one state of [`LOOK_TABS`].
fn show_tab(ui: &ParametersPanelUnit, tab: i32, library: bool) {
    let viewport = ui.global::<ViewportModel>();
    viewport.set_view_owner(if library { 2 } else { 1 });
    viewport.set_shows_editor_design(!library);
    ui.global::<ParametersModel>().invoke_show_panel(0);
    pump(0);
    ui.global::<ParametersModel>().invoke_show_panel(tab);
    pump(0);
}

/// Scrolls the tab from its top until the button `label` is in sight: the queries see only
/// what is in the view.
fn scroll_to_button(ui: &ParametersPanelUnit, label: &str) -> ElementHandle {
    wheel(&find_id(ui, "FadedScroll::scroll"), 10000.0);
    pump(300);
    for _ in 0..100 {
        let shown = ElementHandle::find_by_accessible_label(ui, label)
            .find(|element| element.accessible_role() == Some(AccessibleRole::Button));
        if let Some(button) = shown {
            return button;
        }
        wheel(&find_id(ui, "FadedScroll::scroll"), -60.0);
        pump(300);
    }
    panic!("the button {label} never came into sight");
}

/// Scrolls the tab `name` to its end. Answers its content height and the room between its
/// lowest element and the edge of the scroll area.
fn end_of_tab(ui: &ParametersPanelUnit, name: &str) -> (f32, f32) {
    pump(0);
    wheel(&find_id(ui, "FadedScroll::scroll"), -10000.0);
    pump(300);
    let scroll = find_id(ui, "FadedScroll::scroll");
    let edge = scroll.absolute_position().y + scroll.size().height;
    let shown = ui
        .root_element()
        .query_descendants()
        .match_inherits(name)
        .find_first()
        .expect("the tab is on screen");
    let lowest = shown
        .query_descendants()
        .find_all()
        .iter()
        .filter(|element| element.size().width > 0.0 && element.size().height > 0.0)
        .map(|element| element.absolute_position().y + element.size().height)
        .fold(f32::MIN, f32::max);
    (lowest - shown.absolute_position().y, edge - lowest)
}

#[test]
fn each_look_tab_ends_where_its_content_ends() {
    on_ui_thread(|| {
        let ui = short_panel();
        for (tab, name, library) in LOOK_TABS {
            show_tab(&ui, tab, library);
            let (_, room) = end_of_tab(&ui, name);
            assert!((8.0..=24.0).contains(&room), "{name}, library {library}: {room}");
        }
    });
}

#[test]
fn a_note_of_two_lines_pushes_the_rows_below_it() {
    on_ui_thread(|| {
        let ui = short_panel();
        let settings = ui.global::<SettingsModel>();
        for (tab, name, library) in [
            (1, "StoneTab", true),
            (2, "LightingTab", false),
            (3, "RenderOutputTab", false),
        ] {
            let set = |text: &str| match tab {
                1 => settings.set_library_width_note(text.into()),
                2 => settings.set_env_map_status(text.into()),
                _ => settings.set_live_compute_effective_note(text.into()),
            };
            set("one line");
            show_tab(&ui, tab, library);
            if tab == 3 {
                scroll_to_button(&ui, "Compute").invoke_accessible_default_action();
                pump(300);
            }
            let (one, _) = end_of_tab(&ui, name);
            set("two\nlines");
            let (two, room) = end_of_tab(&ui, name);
            assert!(two - one >= 8.0, "{name}: {one} then {two}");
            assert!((8.0..=24.0).contains(&room), "{name}: {room}");
            set("");
        }
    });
}

/// A stored variant closes the popup with its editor; a popup that shows only the list stays.
#[test]
fn a_stored_variant_closes_the_pictures_color_popup() {
    on_ui_thread(|| {
        let ui = RenderColorControlUnit::new().expect("the unit is built");
        let viewport = ui.global::<ViewportModel>();
        viewport.set_render_color_summary("Blue".into());
        viewport.set_render_color_targets_design(true);
        pump(0);
        let colour = ui.global::<BodyColorEditorModel>();
        let opened = Calls::<ColorEditorHost>::default();
        let (sink, weak) = (opened.sink(), ui.as_weak());
        colour.on_open_requested(move |host| {
            sink(host);
            if let Some(ui) = weak.upgrade() {
                ui.global::<BodyColorEditorModel>().set_open_host(host);
            }
        });
        click(&find(&ui, AccessibleRole::Button, "Color: Blue"));
        pump(0);

        colour.set_variants_saved(1);
        pump(0);
        assert!(exists(&ui, "Color Menu"));

        click(&find(
            &ui,
            AccessibleRole::RadioButton,
            "Custom Color (Tone, Saturation, Hue)...",
        ));
        pump(0);
        assert_eq!(opened.take(), [ColorEditorHost::Picture]);
        assert!(exists(&ui, "Apply Color"));

        colour.set_saved_host(ColorEditorHost::Picture);
        colour.set_variants_saved(2);
        pump(0);
        assert!(!exists(&ui, "Color Menu"));
        assert!(!exists(&ui, "Apply Color"));
    });
}

/// The color popup goes with a save of its own and with no other, and a popup that closes gives
/// its editor back.
#[test]
fn a_stored_save_closes_the_editor_it_was_made_in() {
    const CUSTOM: &str = "Custom Color (Tone, Saturation, Hue)...";
    on_ui_thread(|| {
        let ui = RenderColorControlUnit::new().expect("the unit is built");
        let viewport = ui.global::<ViewportModel>();
        viewport.set_render_color_summary("Blue".into());
        viewport.set_render_color_targets_design(true);
        pump(0);
        let colour = ui.global::<BodyColorEditorModel>();
        let opened = Calls::<ColorEditorHost>::default();
        let (sink, weak) = (opened.sink(), ui.as_weak());
        colour.on_open_requested(move |host| {
            sink(host);
            if let Some(ui) = weak.upgrade() {
                ui.global::<BodyColorEditorModel>().set_open_host(host);
            }
        });
        let closed = Calls::<ColorEditorHost>::default();
        let (sink, weak) = (closed.sink(), ui.as_weak());
        colour.on_close_requested(move |host| {
            sink(host);
            if let Some(ui) = weak.upgrade() {
                ui.global::<BodyColorEditorModel>()
                    .set_open_host(ColorEditorHost::None);
            }
        });
        let open_the_editor = || {
            click(&find(&ui, AccessibleRole::Button, "Color: Blue"));
            pump(0);
            click(&find(&ui, AccessibleRole::RadioButton, CUSTOM));
            pump(0);
        };

        open_the_editor();
        assert_eq!(opened.take(), [ColorEditorHost::Picture]);
        assert!(exists(&ui, "Apply Color"));

        colour.set_saved_host(ColorEditorHost::StoneTab);
        colour.set_variants_saved(1);
        pump(0);
        assert!(exists(&ui, "Color Menu"));
        assert!(exists(&ui, "Apply Color"));

        colour.set_open_host(ColorEditorHost::None);
        colour.set_saved_host(ColorEditorHost::Picture);
        colour.set_variants_saved(2);
        pump(0);
        assert!(!exists(&ui, "Color Menu"));

        closed.clear();
        open_the_editor();
        // A press outside the popup closes it.
        click_at(&ui, 390.0, 890.0);
        pump(0);
        assert!(!exists(&ui, "Color Menu"));
        assert_eq!(closed.take().last(), Some(&ColorEditorHost::Picture));
    });
}

/// Fails when the pill loses its binding to the fit of a typical zoning.
#[test]
fn the_color_control_says_matching_while_a_zoning_is_fitted() {
    on_ui_thread(|| {
        let ui = RenderColorControlUnit::new().expect("the unit is built");
        ui.global::<Zoning>().set_typical_pattern_busy(true);
        pump(0);
        assert!(exists(&ui, "Matching..."));
        assert!(!exists(&ui, "Color"));
        ui.global::<Zoning>().set_typical_pattern_busy(false);
        pump(0);
        assert!(exists(&ui, "Color"));
        assert!(!exists(&ui, "Matching..."));
    });
}

/// Fails when the pill loses its word.
#[test]
fn the_color_control_names_itself() {
    on_ui_thread(|| {
        let ui = RenderColorControlUnit::new().expect("the unit is built");
        pump(0);
        assert!(exists(&ui, "Color"));
        ui.global::<Zoning>().set_typical_pattern_busy(true);
        pump(0);
        assert!(exists(&ui, "Matching..."));
        assert!(!exists(&ui, "Color"));
    });
}
