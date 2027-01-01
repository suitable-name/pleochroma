//! The program-wide choices through the page's own controls: the Preferences dialog, the
//! Simple | Advanced switch, High Contrast, Interface Scale, Larger Handles, the command
//! palette, the glossary and User Guide text, and the lessons about them.

use std::{fs, path::Path};

use pleochroma_editor::{
    guide::{Interface, PARKED_FILES},
    manipulate::text,
};
use pleochroma_web::{
    AppModel, CommandPaletteModel, GlossaryModel, GuideModel, InspectorModel, ManipulateModel,
    OptimizeModel, PreferencesModel, RenderModel, RetargetModel, SolidModel, StoneModel, Theme,
    TierTableModel,
    harness::{Browser, Page},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, open},
    drags::{show_tier, solid_tab},
    material_rules::step_combo,
};

/// `AppModel.view-tab` of the Diagram tab (Alt+3).
const DIAGRAM: i32 = 2;

/// The center-point design's first pavilion row.
const PAVILION: i32 = 1;

const SNAP_SWITCH: &str = "Snap Angle and Depth When Dragging";
const SIMPLE_CARD: &str = "Simple";
const ADVANCED_CARD: &str = "Advanced";
const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";

fn prefs_open(page: &Page) -> bool {
    page.ui().global::<PreferencesModel>().get_dialog_open()
}

fn simple(page: &Page) -> bool {
    page.ui().global::<PreferencesModel>().get_simple_mode()
}

fn palette_open(page: &Page) -> bool {
    page.ui().global::<CommandPaletteModel>().get_open()
}

fn selected_row(page: &Page) -> i32 {
    page.ui().global::<CommandPaletteModel>().get_selected()
}

fn highlighted_title(page: &Page) -> String {
    let at = usize::try_from(selected_row(page)).expect("a row is highlighted");
    page.ui()
        .global::<CommandPaletteModel>()
        .get_rows()
        .row_data(at)
        .expect("the row is listed")
        .title
        .to_string()
}

fn step_done(page: &Page) -> bool {
    page.wait_ms(100);
    page.ui().global::<GuideModel>().get_step_done()
}

fn scale_factor(page: &Page) -> f32 {
    page.ui().window().scale_factor()
}

fn solid_pixels(page: &Page) -> Vec<u8> {
    page.ui()
        .global::<SolidModel>()
        .get_frame()
        .to_rgba8()
        .expect("the Solid view has a picture")
        .as_bytes()
        .to_vec()
}

/// One way into the preferences and the way out that goes with it.
struct PrefsRoute {
    into: fn(&Page),
    out: fn(&Page),
}

/// Fails when the Edit menu or Ctrl+, no longer opens Preferences, when Done, Escape
/// or a click beside the card leaves it open, or closes it without `preferences_closed`.
#[test]
fn every_way_into_and_out_of_the_preferences_works_and_reports_the_close() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let routes = [
            PrefsRoute {
                into: |page| {
                    page.click("Edit");
                    page.click("Preferences... (Ctrl+,)");
                },
                out: |page| page.click("Done"),
            },
            PrefsRoute {
                into: |page| page.press("Ctrl+,"),
                out: |page| page.press("Escape"),
            },
            PrefsRoute {
                into: |page| page.press("Ctrl+,"),
                out: |page| page.click_at((20.0, 400.0)),
            },
        ];
        for (at, PrefsRoute { into, out }) in routes.into_iter().enumerate() {
            page.enter_lesson_step("app-command-palette", "A search box for the page's actions");
            assert_eq!(page.lesson_events(), [] as [String; 0], "route {at}");
            into(page);
            assert!(prefs_open(page), "route {at} opens");
            out(page);
            assert!(!prefs_open(page), "route {at} closes");
            assert_eq!(page.lesson_events(), ["preferences_closed"], "route {at}");
        }
    });
}

/// Fails when a lesson step that locks the advanced group still lets the pill
/// switch the interface, or the menu item or Ctrl+, open Preferences.
#[test]
fn a_step_that_locks_the_advanced_group_locks_the_pill_and_the_preferences() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.enter_lesson_step("app-glossary", "Words of the craft");
        assert!(!page.ui().global::<GuideModel>().invoke_allows_advanced());

        page.click("Advanced Interface");
        assert!(simple(page), "the locked pill does not switch");
        page.press("Ctrl+,");
        assert!(!prefs_open(page), "Ctrl+, is locked");
        page.click("Edit");
        page.click("Preferences... (Ctrl+,)");
        assert!(!prefs_open(page), "the menu item is locked");
    });
}

/// Fails when the Snap switch keeps a state of its own instead of the Snap pill's, or
/// the choice is not stored for the next page load.
#[test]
fn the_snap_switch_writes_the_pills_state_and_the_next_load_reads_it() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        page.click("Solid");
        let off = || page.ui().global::<ManipulateModel>().get_snap_off();
        assert!(!off());
        page.click("Snap");
        assert!(off(), "the pill");

        page.press("Ctrl+,");
        page.click(SNAP_SWITCH);
        assert!(
            !off(),
            "the switch showed the pill off and switched snapping on"
        );
        page.click(SNAP_SWITCH);
        assert!(off());
        page.click("Done");
        page.wait_ms(1000);
        assert!(page.app().preferences.snap_off);
    });
    browser.page(|page| {
        assert!(page.ui().global::<ManipulateModel>().get_snap_off());
    });
}

/// Fails when a first start is not Simple, a click on the lit half changes anything,
/// the pill and the two Preferences cards are not one switch, the choice is not stored, or
/// Keep the Design's Look follows a later switch instead of the mode at start.
#[test]
fn the_pill_and_the_preferences_are_one_stored_switch() {
    let mut browser = Browser::new();
    browser.page(|page| {
        let keeps = || page.ui().global::<OptimizeModel>().get_keep_look();
        assert!(simple(page), "a first start is Simple");
        assert!(keeps());

        page.click("Simple Interface");
        assert!(simple(page));
        assert_eq!(page.app().preferences.interface, Interface::Simple);
        page.click("Advanced Interface");
        assert!(!simple(page));
        assert!(keeps(), "a later switch leaves Keep the Design's Look");

        page.press("Ctrl+,");
        page.click_control(SIMPLE_CARD);
        assert!(simple(page));
        page.click_control(ADVANCED_CARD);
        assert!(!simple(page));
        page.click("Done");
        page.wait_ms(1000);
    });
    browser.page(|page| {
        assert!(!simple(page), "Advanced is restored");
        assert!(!page.ui().global::<OptimizeModel>().get_keep_look());
    });
}

/// Fails when the lesson's switch step is met by a click that changes nothing,
/// or is not met when the pill switches the interface.
#[test]
fn the_interface_lessons_switch_step_is_met_by_the_pill() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.enter_lesson_step("prefs-interface-mode", "Switch the interface");
        page.click("Simple Interface");
        assert!(!step_done(page), "the lit half changes nothing");
        assert_eq!(page.lesson_events(), [] as [String; 0]);

        page.click("Advanced Interface");
        assert_eq!(page.lesson_events(), ["interface_mode_changed"]);
        assert!(step_done(page));
    });
}

/// Fails when the High Contrast switch does not reach the theme, or the
/// lesson's step is met before Preferences is closed or never.
#[test]
fn the_high_contrast_lesson_is_met_by_the_switch_and_done() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.enter_lesson_step("prefs-high-contrast", "Switch it on");
        page.press("Ctrl+,");
        page.click("High Contrast");
        assert!(page.ui().global::<Theme>().get_high_contrast());
        assert!(!step_done(page), "Preferences is still open");
        page.click("Done");
        assert!(step_done(page));
    });
}

/// Fails when switching High Contrast leaves the Solid picture as it was drawn, or a
/// new page load forgets the choice.
#[test]
fn high_contrast_redraws_the_solid_picture_and_is_kept() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        page.click("Solid");
        page.wait_ms(500);
        let plain = solid_pixels(page);

        page.press("Ctrl+,");
        page.click("High Contrast");
        page.click("Done");
        page.wait_ms(500);
        assert!(page.ui().global::<Theme>().get_high_contrast());
        assert_ne!(solid_pixels(page), plain, "the picture is replanned");
        page.wait_ms(1000);
    });
    browser.page(|page| {
        assert!(page.ui().global::<Theme>().get_high_contrast());
    });
}

/// Fails when a picked scale does not rescale the running window, or the next page load
/// starts at another scale.
#[test]
fn a_picked_scale_applies_at_once_and_after_a_reload() {
    let mut browser = Browser::new();
    browser.page(|page| {
        assert!((scale_factor(page) - 1.0).abs() < 1.0e-6);
        page.press("Ctrl+,");
        // Automatic, 75, 90, 100, 110, 125.
        step_combo(page, "Interface Scale", "Down", 5);
        assert!(
            (scale_factor(page) - 1.25).abs() < 1.0e-6,
            "{}",
            scale_factor(page)
        );
        assert_eq!(page.app().preferences.ui_scale_percent, 125);
        page.click("Done");
        page.wait_ms(1000);
    });
    browser.page(|page| {
        assert!(
            (scale_factor(page) - 1.25).abs() < 1.0e-6,
            "{}",
            scale_factor(page)
        );
    });
}

/// Fails when the scale lesson's step is met before Preferences is closed, or a picked
/// scale and Done do not meet it.
#[test]
fn the_scale_lesson_is_met_by_a_picked_scale_and_done() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.enter_lesson_step("prefs-interface-scale", "Choose a scale");
        page.press("Ctrl+,");
        step_combo(page, "Interface Scale", "Down", 1);
        assert!(!step_done(page), "Preferences is still open");
        page.click("Done");
        assert!(step_done(page));
    });
}

/// The point 16 pixels past the depth handle's tip, away from the handles' anchor: outside the
/// 12 pixel grab radius and inside the 19.2 pixel one.
fn past_the_depth_tip(page: &Page) -> (f32, f32) {
    let (tip, anchor) = (page.depth_tip(), page.handle_anchor());
    let (dx, dy) = (tip.0 - anchor.0, tip.1 - anchor.1);
    let step = 16.0 / dx.hypot(dy).max(1.0);
    (dx.mul_add(step, tip.0), dy.mul_add(step, tip.1))
}

fn hovered_at(page: &Page, (x, y): (f32, f32)) -> i32 {
    page.pointer_move(x, y);
    page.ui().global::<ManipulateModel>().get_hovered_handle()
}

/// Fails when Larger Handles does not grow the handle scale and the grab radius, does
/// not explain the selected facet's handles, or is not kept for the next page load.
#[test]
fn larger_handles_are_grabbed_from_further_off_explained_and_kept() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        solid_tab(page);
        show_tier(page, PAVILION, "Bottom");
        let near = past_the_depth_tip(page);
        assert_eq!(hovered_at(page, near), -1, "outside the normal radius");

        page.press("Ctrl+,");
        page.click("Larger Handles");
        page.click("Done");
        page.wait_ms(500);
        let model = page.ui().global::<ManipulateModel>();
        assert!((model.get_handle_scale() - 1.6).abs() < 1.0e-6);
        assert_eq!(
            model.get_hint_text().to_string(),
            text::handle_select_hint("P1")
        );
        let near = past_the_depth_tip(page);
        assert_ne!(hovered_at(page, near), -1, "inside the larger radius");
        page.wait_ms(1000);
    });
    browser.page(|page| {
        let scale = page.ui().global::<ManipulateModel>().get_handle_scale();
        assert!((scale - 1.6).abs() < 1.0e-6, "{scale}");
    });
}

/// Fails when the handles lesson's step is met before Preferences is closed, or the
/// switch and Done do not meet it.
#[test]
fn the_handles_lesson_is_met_by_the_switch_and_done() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.enter_lesson_step("prefs-larger-handles", "Switch it on");
        page.press("Ctrl+,");
        page.click("Larger Handles");
        assert!(!step_done(page), "Preferences is still open");
        page.click("Done");
        assert!(step_done(page));
    });
}

/// Fails when the palette lesson's step is not met by opening the palette and running
/// Diagram Tab from it.
#[test]
fn the_palette_lesson_is_met_by_running_the_diagram_tab() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        assert_ne!(page.ui().global::<AppModel>().get_view_tab(), DIAGRAM);
        page.enter_lesson_step("app-command-palette", "Run a command");
        assert!(!step_done(page));
        page.press("Ctrl+K");
        page.type_text("diag");
        page.press("Return");
        page.wait_ms(50);
        assert_eq!(page.ui().global::<AppModel>().get_view_tab(), DIAGRAM);
        assert!(step_done(page));
    });
}

/// Fails when the Edit menu does not open the palette, Ctrl+Shift+P does, a key of the
/// list (End, Home, the arrows with their wrap, the page keys) moves nowhere, Tab leaves the
/// search box, or Escape or Ctrl+K does not close it.
#[test]
fn the_palette_opens_moves_and_closes_by_its_keys() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.press("Ctrl+Shift+P");
        assert!(!palette_open(page), "Ctrl+Shift+P is the browser's");
        page.click("Edit");
        page.click("Command Palette... (Ctrl+K)");
        assert!(palette_open(page));

        let rows = page.ui().global::<CommandPaletteModel>().get_rows();
        let last = i32::try_from(rows.row_count()).expect("a row count") - 1;
        page.press("End");
        assert_eq!(selected_row(page), last);
        page.press("Down");
        assert_eq!(selected_row(page), 0, "Down wraps");
        page.press("Up");
        assert_eq!(selected_row(page), last, "Up wraps");
        page.press("Home");
        assert_eq!(selected_row(page), 0);
        page.press("PageDown");
        assert!(selected_row(page) > 0);
        page.press("PageUp");
        assert_eq!(selected_row(page), 0);
        page.press("Tab");
        page.type_text("diag");
        assert_eq!(highlighted_title(page), "Diagram Tab", "Tab is swallowed");

        page.press("Escape");
        assert!(!palette_open(page));
        page.press("Ctrl+K");
        assert!(palette_open(page));
        page.press("Ctrl+K");
        assert!(!palette_open(page));
    });
}

/// Fails when the command just run is not the first row of an empty search.
#[test]
fn the_command_run_last_leads_an_empty_search() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.press("Ctrl+K");
        assert_ne!(highlighted_title(page), "Diagram Tab");
        page.type_text("diag");
        page.press("Return");
        page.wait_ms(50);
        page.press("Ctrl+K");
        assert_eq!(highlighted_title(page), "Diagram Tab");
    });
}

/// Fails when a hidden render or Optimize setting off its default goes unsaid in
/// Simple, or the note stays once it is back.
#[test]
fn the_optimize_tab_and_the_render_panel_say_a_hidden_setting_is_in_use() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.click("Advanced Interface");
        page.show_inspector_tab(2);
        page.click("Polish");
        page.click("Simple Interface");
        assert_eq!(page.count(NOTE), 1, "Optimize tab");
        page.click("Advanced Interface");
        page.click("Polish");
        page.click("Simple Interface");
        assert_eq!(page.count(NOTE), 0);

        page.click("Advanced Interface");
        page.click("Render");
        page.ui().global::<RenderModel>().set_panel_open(true);
        page.settle();
        // Picked on its pill: an engine written to the model alone is overwritten by the
        // next sync of the panel from the settings, and Fire never shows.
        page.click_control("Ray-Traced");
        page.wait_ms(300);
        page.scroll_into_view("Fire");
        page.click_control("Fire");
        page.click("Simple Interface");
        // The note heads the panel, which still stands scrolled down to where Fire was.
        page.scroll_into_view(NOTE);
        assert_eq!(page.count(NOTE), 1, "render panel");
    });
}

/// Fails when the Preform, Tier or Stone tab or the Retarget dialog holds a hidden
/// value in Simple without saying so.
#[test]
fn the_tabs_and_the_retarget_dialog_say_a_hidden_value_is_in_use() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let inspector = page.ui().global::<InspectorModel>();
        assert!(simple(page));

        page.show_inspector_tab(1);
        assert_eq!(page.count(NOTE), 0, "Preform");
        inspector.set_preform_y_offset_mm("0.5".into());
        page.settle();
        assert_eq!(page.count(NOTE), 1, "Preform");

        page.ui()
            .global::<TierTableModel>()
            .invoke_select_tier(PAVILION);
        page.show_inspector_tab(0);
        assert_eq!(page.count(NOTE), 0, "Tier");
        inspector.set_hides_values(true);
        page.settle();
        assert_eq!(page.count(NOTE), 1, "Tier");

        page.show_inspector_tab(5);
        assert_eq!(page.count(NOTE), 0, "Stone");
        let stone = page.ui().global::<StoneModel>();
        let sapphire = stone
            .get_material_options()
            .iter()
            .position(|option| option == "Sapphire")
            .expect("sapphire is listed");
        stone.invoke_material_picked(i32::try_from(sapphire).expect("a short list"));
        stone.invoke_ri_typed("1.9".into());
        stone.invoke_ri_accepted();
        page.settle();
        assert_eq!(page.count(NOTE), 1, "Stone");
        // The pick and the index, so that the Retarget part finds the design it expects.
        page.ui().global::<AppModel>().invoke_undo();
        page.ui().global::<AppModel>().invoke_undo();
        page.settle();

        page.show_inspector_tab(4);
        let retarget = page.ui().global::<RetargetModel>();
        retarget.invoke_open();
        page.settle();
        assert_eq!(page.count(NOTE), 0, "Retarget");
        retarget.set_mode_index(1);
        page.settle();
        assert_eq!(page.count(NOTE), 1, "Retarget");
    });
}

/// Fails when the manual's glossary file as it ships does not load into the dialog
/// with its terms, or keeps a citation of a chapter the browser does not have.
#[test]
fn the_shipped_glossary_loads_without_chapter_citations() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../pleochroma-cut/docs/manual/appendix-a-glossary.md");
    let shipped = fs::read_to_string(&path).expect("the manual's glossary file");
    Browser::new().page(|page| {
        page.serve("appendix-a-glossary.md", &shipped);
        page.click("Help");
        page.click("Glossary");
        let model = page.ui().global::<GlossaryModel>();
        assert_eq!(model.get_status(), 1, "the terms are loaded");
        assert!(model.get_total() > 50, "{}", model.get_total());
        page.type_text("mast");
        assert!(model.get_rows().iter().any(|row| row.term == "Mast"));
        page.click("Clear the Search");
        page.type_text("chapter");
        assert_eq!(model.get_rows().row_count(), 0, "no term cites a chapter");
    });
}

/// How the User Guide and README name a parked control of `PARKED_FILES`.
fn named_as(label: &'static str) -> &'static str {
    match label {
        "Strategy" | "Orbit" | "File says this tier" => "the Strategy, Orbit and File says lines",
        "Filter tiers by name, index, block or strategy..." => "the tier filter box",
        "Girdle Y-Offset (mm; positive moves the girdle plane toward the crown)" => {
            "Girdle Y-Offset"
        }
        "Mode" => "the Retarget Mode row",
        "Coefficients" => "Material Editor's Coefficients",
        "Curves" => "Per-Axis Curves",
        other => other,
    }
}

/// Fails when the User Guide or the README leaves out a control that Simple
/// hides, or the guide no longer names the glossary.
#[test]
fn the_user_guide_names_everything_simple_hides_and_the_glossary() {
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md");
    let readme = fs::read_to_string(readme).expect("the web README");
    let readme = readme.split_whitespace().collect::<Vec<_>>().join(" ");
    Browser::new().page(|page| {
        page.click("Help");
        page.click("User Guide");
        let labels = page.labels();
        let hides = labels
            .iter()
            .find(|label| label.contains("Simple hides"))
            .expect("the guide says what Simple hides");
        for &(label, _) in PARKED_FILES {
            let said = named_as(label);
            assert!(hides.contains(said), "the guide does not name {said:?}");
            assert!(readme.contains(said), "the README does not name {said:?}");
        }
        // The sentence stands further down the guide: what is scrolled out of view is not
        // among the labels read above.
        page.scroll_into_view("Help > Glossary explains the words of cutting and optics.");
        let labels = page.labels();
        assert!(
            labels
                .iter()
                .any(|label| label == "Help > Glossary explains the words of cutting and optics.")
        );
    });
}
