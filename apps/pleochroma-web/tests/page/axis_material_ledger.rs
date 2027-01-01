//! Crystal Axis and custom material behaviors through the real controls: the card's lesson
//! events and locks, the stored toggle, the metrics figures, the silk lines, the handle hints
//! and a held drag, and the library after a save, a reload and a delete.

use pleochroma_cut_core::{AxisPreset, ColorPresetId, Design, StoneRenderEffects};
use pleochroma_editor::{
    guide::viewing_events::{
        CRYSTAL_AXIS_AS_MATERIAL, CRYSTAL_AXIS_SET_FOR_STONE, CRYSTAL_SECOND_AXIS_CHANGED,
        color_preset_event, geometry_preset_event,
    },
    manipulate::crystal_axis::{AXIS_HANDLE_HINT, SECOND_HANDLE_HINT},
};
use pleochroma_web::{
    ClarityModel, CrystalAxisModel, ManipulateModel, MetricsModel, PreferencesModel, StoneModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::{
    axis_overlay::{handle, render_with, solid_axis, undo_steps},
    crystal_axis::{press, show_card, tanzanite},
    designs::{center_points, center_points_design, design_text, file_text, open},
    material_editor::{open_editor, open_stage, pick_material, press_button, rename, stored},
};

/// The inspector's Stone tab.
const STONE: i32 = 5;

/// What the card says while the picture does not follow the design.
const UNLINKED: &str = "The picture uses the Render Settings' own material: switch Linked to \
    Design on to see this axis.";

/// A Sapphire design with its axis set for the stone at `tilt`.
fn sapphire(tilt: f64) -> Design {
    let mut design = center_points_design(41.0);
    design.material.name = Some("Sapphire".to_owned());
    design.render_effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: tilt,
        ..StoneRenderEffects::default()
    };
    design
}

/// Every button of the card reports the desktop's lesson event. Fails when a click
/// edits the design and raises nothing, or raises another button's event.
#[test]
fn every_axis_button_raises_its_lesson_event() {
    Browser::new().page(|page| {
        open(page, &file_text(&tanzanite()));
        show_card(page);
        for (label, event) in [
            ("As Material", CRYSTAL_AXIS_AS_MATERIAL),
            ("Set for This Stone", CRYSTAL_AXIS_SET_FOR_STONE),
            (
                "Through the Table",
                geometry_preset_event(AxisPreset::ThroughTheTable),
            ),
            (
                "In the Table Plane",
                geometry_preset_event(AxisPreset::InTheTablePlane),
            ),
            (
                "Along the Width",
                geometry_preset_event(AxisPreset::AlongTheWidth),
            ),
            (
                "Best Blue Face-Up",
                color_preset_event(ColorPresetId::BestBlueFaceUp),
            ),
            (
                "Violet Face-Up",
                color_preset_event(ColorPresetId::VioletFaceUp),
            ),
            ("Not Set", CRYSTAL_SECOND_AXIS_CHANGED),
        ] {
            page.enter_lesson_step("materials-best-blue-tanzanite", "Set the Second Axis");
            assert!(!page.lesson_events().iter().any(|seen| seen == event));
            press(page, label);
            assert!(
                page.lesson_events().iter().any(|seen| seen == event),
                "{label}: {:?}",
                page.lesson_events()
            );
        }
    });
}

/// The card works in the Simple interface, says so when the picture is unlinked, and a
/// step that locks the design disables its presets. Fails when the card hides behind
/// Advanced, stays silent under an unlinked render or takes clicks on a locked step.
#[test]
fn the_axis_card_shows_in_simple_mode_locks_and_names_the_unlinked_render() {
    Browser::new().page(|page| {
        page.ui().global::<PreferencesModel>().set_simple_mode(true);
        open(page, &file_text(&sapphire(0.0)));
        show_card(page);
        assert_eq!(page.control_enabled("Through the Table"), Some(true));
        assert!(!page.has(UNLINKED));

        render_with(page, "Diamond");
        show_card(page);
        assert!(page.has(UNLINKED));

        page.enter_lesson_step("materials-set-crystal-axis", "Undo the turn");
        show_card(page);
        assert_eq!(page.control_enabled("Through the Table"), Some(false));
        assert_eq!(page.control_enabled("In the Table Plane"), Some(false));
    });
}

/// The Crystal Axis pill is stored and comes back after a reload. Fails when the
/// click only flips the model.
#[test]
fn the_axis_pill_survives_a_reload() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &file_text(&sapphire(0.0)));
        assert!(!page.ui().global::<CrystalAxisModel>().get_show_axis());
        page.click_control("Crystal Axis");
        page.wait_ms(3_000);
        assert!(page.app().settings.axis.show_crystal_axis);
    });
    browser.page(|page| {
        assert!(page.ui().global::<CrystalAxisModel>().get_show_axis());
    });
}

/// Setting the axis shows the line for this session and stores nothing. Fails when
/// the first set writes the preference.
#[test]
fn setting_the_axis_shows_the_line_for_the_session_only() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &file_text(&sapphire(0.0)));
        show_card(page);
        press(page, "In the Table Plane");
        assert!(page.ui().global::<CrystalAxisModel>().get_show_axis());
        page.wait_ms(3_000);
        assert!(!page.app().settings.axis.show_crystal_axis);
    });
    browser.page(|page| {
        assert!(!page.ui().global::<CrystalAxisModel>().get_show_axis());
    });
}

/// The metrics show the traced axis angle and Doubling, and neither under an unlinked
/// Diamond render. Fails when the figures are not pushed or ignore the link.
#[test]
fn the_metrics_axis_figures_follow_the_link() {
    Browser::new().page(|page| {
        open(page, &file_text(&sapphire(90.0)));
        page.wait_ms(500);
        let metrics = page.ui().global::<MetricsModel>();
        assert_eq!(metrics.get_axis_text().as_str(), "90\u{b0}");
        assert!(metrics.get_doubling_shown());

        render_with(page, "Diamond");
        page.wait_ms(500);
        assert_eq!(metrics.get_axis_text().as_str(), "");
        assert!(!metrics.get_doubling_shown());
    });
}

/// The drawn silk lines as `(x0, y0, x1, y1)`.
fn silk(page: &Page) -> Vec<(f32, f32, f32, f32)> {
    page.ui()
        .global::<CrystalAxisModel>()
        .get_silk_lines()
        .iter()
        .map(|line| (line.x0, line.y0, line.x1, line.y1))
        .collect()
}

/// Show Silk Directions draws the lines of the chosen silk, they turn with
/// the crystal axis, and the switch edits nothing. Fails when no line is drawn, the lines
/// ignore the axis or the view aid is written into the design.
#[test]
fn the_silk_lines_follow_the_axis_and_are_not_saved() {
    Browser::new().page(|page| {
        open(page, &file_text(&sapphire(0.0)));
        page.show_inspector_tab(STONE);
        page.ui().global::<StoneModel>().set_clarity_folded(false);
        page.settle();
        press(page, "Star Silk");
        let before = design_text(page);
        let steps = undo_steps(page);
        assert_eq!(silk(page), []);

        press(page, "Show Silk Directions");
        assert!(
            page.ui()
                .global::<ClarityModel>()
                .get_show_silk_directions()
        );
        let along_the_table = silk(page);
        assert_ne!(along_the_table.len(), 0);
        assert_eq!(design_text(page), before);
        assert_eq!(undo_steps(page), steps);

        show_card(page);
        press(page, "In the Table Plane");
        assert_ne!(silk(page), along_the_table, "the silk turns with the axis");

        page.show_inspector_tab(STONE);
        press(page, "Show Silk Directions");
        assert_eq!(silk(page), []);
    });
}

/// The handle hint as the manipulate hint line shows it.
fn hint(page: &Page) -> String {
    page.ui()
        .global::<ManipulateModel>()
        .get_hint_text()
        .to_string()
}

/// The pointer over either handle lights it and shows its hint, and leaving clears
/// both. Fails when the hover is not wired or the two hints are swapped.
#[test]
fn hovering_a_handle_shows_its_hint() {
    Browser::new().page(|page| {
        open(page, &file_text(&tanzanite()));
        page.click_control("Crystal Axis");
        page.click("Solid");
        page.wait_ms(500);
        let model = page.ui().global::<CrystalAxisModel>();
        let (x, y, width, height) = page.rect_of_id("MainArea::solid-view");

        let axis = handle(page, "MainArea::solid-view");
        page.pointer_move(axis.0, axis.1);
        assert_eq!(model.get_hovered(), 0);
        assert_eq!(hint(page), AXIS_HANDLE_HINT);

        let second = model.get_second_line();
        page.pointer_move(x + second.x1, y + second.y1);
        assert_eq!(model.get_hovered(), 1);
        assert_eq!(hint(page), SECOND_HANDLE_HINT);

        page.pointer_move(width.mul_add(0.05, x), height.mul_add(0.5, y));
        assert_eq!(model.get_hovered(), -1);
        assert_ne!(hint(page), SECOND_HANDLE_HINT);
    });
}

/// A pointer held still longer than the coalescing window does not split the drag.
/// Fails when a move is stamped with its own time instead of the gesture's.
#[test]
fn a_handle_held_still_stays_one_undo_step() {
    Browser::new().page(|page| {
        solid_axis(page);
        let before = design_text(page);
        let tip = handle(page, "MainArea::solid-view");
        page.pointer_move(tip.0, tip.1);
        page.pointer_down(tip.0, tip.1);
        page.pointer_move(tip.0 + 30.0, tip.1 + 20.0);
        page.wait_ms(3_000);
        page.pointer_move(tip.0 + 60.0, tip.1 + 40.0);
        page.wait_ms(50);
        page.pointer_up(tip.0 + 60.0, tip.1 + 40.0);
        assert_eq!(undo_steps(page), 1);
        page.press("Ctrl+Z");
        page.wait_ms(300);
        assert_eq!(design_text(page), before);
    });
}

/// Whether the Stone tab's Material list offers `name`.
fn listed(page: &Page, name: &str) -> bool {
    page.show_inspector_tab(STONE);
    page.settle();
    page.ui()
        .global::<StoneModel>()
        .get_material_options()
        .iter()
        .any(|option| option == name)
}

/// Whether a message starting with `message` was shown (a save may add the specific gravity).
fn toasted(page: &Page, message: &str) -> bool {
    page.toasts()
        .iter()
        .any(|toast| toast.message.starts_with(message))
}

/// A save puts the material into the list and says so; a delete takes it out of the
/// library and the catalogue and says so. Fails when a write leaves a list behind or is not
/// reported.
#[test]
fn a_save_and_a_delete_update_the_lists_and_are_reported() {
    Browser::new().page(|page| {
        open_stage(page, &center_points(41.0));
        assert!(!listed(page, "My Garnet"));
        open_editor(page);
        rename(page, "My Garnet");
        press_button(page, "save-button");
        assert!(toasted(page, "Saved custom material 'My Garnet'"));
        assert!(listed(page, "My Garnet"));

        pick_material(page, "My Garnet");
        open_editor(page);
        press_button(page, "delete-button");
        page.press("Return");
        assert!(toasted(page, "Deleted material 'My Garnet'"));
        assert!(stored(page, "My Garnet").is_none());
        assert_eq!(page.app().custom_records.len(), 0);
        assert!(
            !page
                .app()
                .custom_materials
                .iter()
                .any(|material| material.name == "My Garnet")
        );
    });
}

/// A saved material is offered again after a reload. Fails when the library lives in
/// the tab only.
#[test]
fn a_saved_material_is_offered_after_a_reload() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        open_editor(page);
        rename(page, "My Garnet");
        press_button(page, "save-button");
    });
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        assert!(listed(page, "My Garnet"));
    });
}
