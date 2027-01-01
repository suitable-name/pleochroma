//! Surface finish, design lighting, Optical Diagnostics and the saved still queue: the
//! behaviors of the browser ledger that no other page test drives through the real controls.

use pleochroma_editor::guide::viewing_events::{
    DESIGN_LIGHTING_SAVED, OPTICAL_DIAGNOSTICS_ENABLED,
};
use pleochroma_web::{
    AppModel, FacetingMachineModel, GuideModel, OpticalModel, SurfaceModel, TierTableModel,
    harness::{
        Browser, Page,
        database::{Key, Value},
    },
};
use pleochroma_web_core::{library_record::LightingRecord, storage_keys::sha256_hex};
use slint::{ComponentHandle, Model};

use crate::{
    design_lighting::{design_id, map, open_file, press_button, rig, save_own, show_panel},
    designs::{center_points, center_points_design, file_text, open},
    optical::diagnose,
    pictures::Tracer,
    still_queue::{FIRST_EDGE, Farm, add_job, jobs, metas, open_jobs, states},
    still_queue_menu::menu,
    surface_finish::{GRADE_LIST, load_crown, open_machine, pick, polished_crown, press, surface},
};

/// The design with a commercial finish on the table alone, so it has exactly one mark.
fn finished_table() -> String {
    use pleochroma_cut_core::design::{SurfaceFinish, SurfaceGrade, TierSurface};
    let mut design = center_points_design(41.0);
    let table = design.tier_ids[4];
    design.tier_surfaces.insert(
        table,
        TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Commercial)),
    );
    file_text(&design)
}

/// How often the note about hidden values stands on the page.
fn hidden_notes(page: &Page) -> usize {
    page.count("Some advanced settings are in use. Switch to Advanced to see them.")
}

/// The browser's Simple interface hides the Surface Finish section, so the Tier tab says that a
/// finish is in use. Fails when the note ignores the finish, or stays after it was taken away.
#[test]
fn the_browser_tier_note_counts_the_finish() {
    Browser::new().page(|page| {
        open(page, &finished_table());
        page.ui().global::<TierTableModel>().invoke_select_tier(4);
        page.show_inspector_tab(0);
        // The panels follow a selection with their next poll, 100 ms of page time later.
        page.wait_ms(300);
        assert_eq!(hidden_notes(page), 1, "a commercial finish");

        page.ui().global::<SurfaceModel>().invoke_grade_chosen(4, 0);
        page.wait_ms(300);
        assert_eq!(hidden_notes(page), 0, "ideal again");

        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_eq!(hidden_notes(page), 1, "after the undo");

        page.ui().global::<TierTableModel>().invoke_select_tier(0);
        page.wait_ms(300);
        assert_eq!(hidden_notes(page), 0, "a tier with nothing hidden");
    });
}

fn marks(page: &Page) -> usize {
    let model = page.ui().global::<SurfaceModel>();
    if model.get_overlay_visible() {
        model.get_ticks().row_count()
    } else {
        0
    }
}

/// The pill above the Render picture, the pill above the Solid picture and the Tier
/// tab's checkbox switch the same marks. Fails when one of the three toggles nothing or keeps a
/// switch of its own.
#[test]
fn both_toolbars_and_the_tier_tab_switch_the_same_marks() {
    Browser::new().page(|page| {
        open(page, &finished_table());
        let mut tracer = Tracer::default();
        tracer.picture(page);
        page.click_control("Surface Finish");
        // The marks come with the next poll of the views.
        page.wait_ms(300);
        assert_eq!(marks(page), 1, "on from the Render toolbar");
        page.click_control("Surface Finish");
        page.wait_ms(300);
        assert_eq!(marks(page), 0, "off from the Render toolbar");

        page.click("Solid");
        page.wait_ms(500);
        page.click_control("Surface Finish");
        page.wait_ms(300);
        assert_eq!(marks(page), 1, "on from the Solid toolbar");

        page.click("Advanced Interface");
        load_crown(page);
        press(page, "Show Surface Finish");
        assert!(!page.ui().global::<SurfaceModel>().get_show_overlay());
        assert_eq!(marks(page), 0, "off from the Tier tab");
    });
}

/// The section is Advanced only; Custom opens its two values, and No Sweep is stored
/// on the tier. Fails when Simple draws the section, Custom draws no values or the box edits
/// nothing.
#[test]
fn the_surface_section_is_advanced_and_custom_opens_its_values() {
    Browser::new().page(|page| {
        open(page, &file_text(&center_points_design(41.0)));
        load_crown(page);
        assert!(!page.has(GRADE_LIST), "Simple draws no Surface Finish");
        page.click("Advanced Interface");
        load_crown(page);
        assert!(page.has(GRADE_LIST));
        assert!(!page.has("Custom Roughness in Nanometers"));

        pick(page, GRADE_LIST, "Custom");
        assert!(page.has("Custom Roughness in Nanometers"));
        assert!(page.has("Custom Anisotropy"));
        assert!(!surface(page).finish.no_sweep);
        press(page, "No Sweep");
        assert!(
            surface(page).finish.no_sweep,
            "the box is stored on the tier"
        );
    });
}

/// Whether some render Worker was given the machine with the mast 30 mm to the side.
fn has_side_mast(farm: &Farm) -> bool {
    farm.effects
        .values()
        .any(|effects| (effects.machine.mast_distance_mm - 30.0).abs() < 1e-3)
}

/// The chosen machine is kept by the browser and is what the render Workers are given
/// for a finished stone. Fails when the reload shows the plain machine again, or the effects
/// keep the default machine.
#[test]
fn the_chosen_machine_is_stored_and_reaches_the_render_workers() {
    let mut browser = Browser::new();
    browser.page(|page| {
        polished_crown(page);
        page.click("Render");
        page.wait_ms(500);
        open_machine(page, true);
        press(page, "Mast to the Side");
        open_machine(page, false);
        let mut farm = Farm::default();
        for _ in 0..600 {
            farm.look(page);
            if has_side_mast(&farm) {
                break;
            }
            if !farm.step(page) {
                page.wait_ms(100);
            }
        }
        assert!(has_side_mast(&farm), "no Worker got the side mast");
        page.wait_ms(1_000);
    });
    browser.page(|page| {
        open_machine(page, true);
        let machine = page.ui().global::<FacetingMachineModel>();
        assert!((machine.get_mast_distance_mm() - 30.0).abs() < 1e-3);
    });
}

fn start_lesson(page: &Page, lesson: &str) {
    page.ui()
        .global::<GuideModel>()
        .invoke_start_guide(lesson.into());
    page.settle();
    page.wait_ms(500);
    page.workers().finish_solves();
    assert!(page.ui().global::<GuideModel>().get_open(), "{lesson}");
}

/// Past the panel's "Done" moment, the open step is `title`.
fn reaches(page: &Page, title: &str) {
    page.wait_ms(1_500);
    assert_eq!(page.ui().global::<GuideModel>().get_current().title, title);
}

/// Whether the open lesson heard `name` since its step began.
fn heard(page: &Page, name: &str) -> bool {
    page.lesson_events().iter().any(|event| event == name)
}

/// The polish lesson's grade steps are finished by the Tier tab's own list. Fails when
/// the browser does not offer the lesson, the step locks the list, or a picked grade does not
/// advance it.
#[test]
fn the_polish_lesson_advances_with_the_grade_list() {
    const LESSON: &str = "materials-polish-quality";
    Browser::new().page(|page| {
        start_lesson(page, LESSON);
        page.enter_lesson_step(LESSON, "Polish the crown");
        let crown = {
            let app = page.app();
            let design = &app.design.as_ref().expect("a design").session.design;
            design
                .tiers
                .iter()
                .position(|tier| tier.name == "Crown Main")
                .expect("the template has Crown Main")
        };
        page.ui()
            .global::<TierTableModel>()
            .invoke_select_tier(i32::try_from(crown).expect("a small table"));
        page.show_inspector_tab(0);
        page.wait_ms(300);

        pick(page, GRADE_LIST, "Commercial");
        reaches(page, "Make it rougher");
        pick(page, GRADE_LIST, "Prepolish");
        reaches(page, "Add haze inside");
    });
}

/// What the browser stores for a design is the record the desktop reads. Fails when
/// the browser writes a lighting format of its own.
#[test]
fn a_saved_browser_lighting_is_the_shared_record() {
    use pleochroma_vault::model::design_lighting::LightingValues;
    let design = center_points(41.0);
    Browser::new().page(|page| {
        open_file(page, "a.psdd", &design);
        show_panel(page);
        save_own(page, 1, 1);
        let wanted = Key::Text(format!("{}/lighting", design_id(page)));
        let records = page.storage().records("side");
        let json = records
            .iter()
            .find(|(key, _)| *key == wanted)
            .and_then(|(_, value)| value.field("json").and_then(Value::as_text))
            .expect("the lighting row");
        let row: LightingRecord = serde_json::from_str(json).expect("the shared row");
        assert_eq!(row.preset_name, rig(1));
        let values = LightingValues::from_json(&row.settings_json).expect("the shared values");
        assert_eq!(values.lighting_rig, rig(1));
        assert_eq!(
            values.env_map_path,
            Some(format!("browser-hdr:{}", sha256_hex(&map(1))))
        );
    });
}

/// The lesson's save step hears the save button. Fails when the browser does not offer
/// the lesson, the step locks the button, or the save raises no event and says nothing.
#[test]
fn the_lighting_lesson_hears_the_save_button() {
    const LESSON: &str = "viewing-design-lighting";
    let design = center_points(41.0);
    Browser::new().page(|page| {
        open_file(page, "a.psdd", &design);
        show_panel(page);
        page.enter_lesson_step(LESSON, "Save it for this design");
        assert!(!heard(page, DESIGN_LIGHTING_SAVED));
        press_button(page, "Use This Lighting for This Design");
        assert!(
            heard(page, DESIGN_LIGHTING_SAVED),
            "{:?}",
            page.lesson_events()
        );
        assert!(
            page.toasts().iter().any(|toast| {
                toast.message == "Saved. This design will open with this lighting."
            })
        );
    });
}

/// The diagnostics lesson's step hears the panel's switch. Fails when the browser does
/// not offer the lesson, the step locks the panel, or ticking the box raises no event.
#[test]
fn the_diagnostics_lesson_hears_the_panel_switch() {
    const LESSON: &str = "viewing-optical-diagnostics";
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.enter_lesson_step(LESSON, "Switch the diagnostics on");
        assert!(!heard(page, OPTICAL_DIAGNOSTICS_ENABLED));
        page.click_control("Diagnostics");
        page.click_control("Enable Optical Diagnostics");
        assert!(
            heard(page, OPTICAL_DIAGNOSTICS_ENABLED),
            "{:?}",
            page.lesson_events()
        );
    });
}

/// An orbit hides the map and its read-out until the picture of the new view has its
/// own. Fails when the old map stays over the turned stone.
#[test]
fn an_orbit_hides_the_map_until_the_new_picture_has_one() {
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &center_points(41.0));
        diagnose(page, &mut tracer);
        page.click_control("Diagnostics");
        let (x, y, width, height) = page.rect_of_id("MainArea::render-view");
        page.pointer_move(width.mul_add(0.5, x), height.mul_add(0.5, y));
        let model = page.ui().global::<OpticalModel>();
        assert_ne!(model.get_hover_text(), "");

        let yaw = page.app().view.yaw;
        let from = (width.mul_add(0.3, x), height.mul_add(0.6, y));
        page.drag(from, (from.0 + 90.0, from.1 - 30.0));
        assert!(page.app().view.yaw != yaw, "the drag orbits");
        assert!(!model.get_ready(), "the map of the old view");
        assert_eq!(model.get_hover_text(), "");
        assert_eq!(model.get_summary(), "");

        tracer.picture(page);
        assert!(model.get_ready(), "the new view has its map");
    });
}

/// The bytes of the map over the picture.
fn map_pixels(page: &Page) -> Vec<u8> {
    let image = page.ui().global::<OpticalModel>().get_image();
    image.to_rgba8().expect("a map").as_bytes().to_vec()
}

/// The panel's layer box, opacity reset, neutral stone and refresh each act. Fails when
/// one of them is drawn and does nothing.
#[test]
fn the_diagnostics_panel_controls_act() {
    Browser::new().page(|page| {
        let mut tracer = Tracer::default();
        open(page, &center_points(41.0));
        diagnose(page, &mut tracer);
        let model = page.ui().global::<OpticalModel>();

        let windowing = model.get_windowing();
        press(page, "Windowing (/)");
        assert_eq!(model.get_windowing(), !windowing);

        model.set_opacity(0.9);
        press(page, "Reset to 45%");
        assert!((model.get_opacity() - 0.45).abs() < 1e-6);

        let over_the_stone = map_pixels(page);
        press(page, "Diagnostic Map on Neutral Stone");
        assert!(model.get_map_mode());
        assert!(map_pixels(page) != over_the_stone, "the map is repainted");

        press(page, "Refresh Diagnostic Map");
        assert!(!model.get_ready(), "the pass starts again");
        tracer.picture(page);
        assert!(model.get_ready());
    });
}

/// File > Render Jobs... opens the window, which says how to fill an empty list. Fails
/// when the menu entry is gone or opens nothing.
#[test]
fn the_file_menu_opens_the_empty_jobs_window() {
    Browser::new().page(|page| {
        page.click("File");
        page.click("Render Jobs...");
        assert!(jobs(page).get_open());
        assert!(page.has("No render jobs. File > Export PNG, then Add to Queue."));
    });
}

/// The row ids of the stored list in its order.
fn order(page: &Page) -> Vec<i64> {
    metas(page).iter().map(|meta| meta.id).collect()
}

/// The menu of a job draws each entry, and Move Up, Move Down, Cancel Job and Restart
/// change that job. Fails when an entry is not drawn or acts on nothing.
#[test]
fn the_row_menu_draws_every_entry_and_moves_cancels_and_restarts() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        for _ in 0..3 {
            add_job(page, FIRST_EDGE);
        }
        open_jobs(page);
        let start = order(page);

        page.click_control("More actions for job 2");
        for entry in [
            "Run job 2 next",
            "Move job 2 up",
            "Move job 2 down",
            "Duplicate job 2",
            "Copy job 2 to materials",
            "Edit job 2",
            "Update job 2 from view",
            "Load view of job 2",
            "Restart job 2 from the menu",
            "Cancel job 2 from the menu",
            "Delete job 2",
            "Close Menu",
        ] {
            assert!(page.has(entry), "{entry}");
        }
        page.click_control("Close Menu");

        menu(page, 2, "Move job 2 up");
        assert_eq!(order(page), [start[1], start[0], start[2]]);
        menu(page, 2, "Move job 2 down");
        assert_eq!(order(page), start);

        menu(page, 1, "Cancel job 1 from the menu");
        assert_eq!(states(page), ["Cancelled", "Queued", "Queued"]);
        menu(page, 1, "Restart job 1 from the menu");
        assert_eq!(states(page), ["Queued", "Queued", "Queued"]);
    });
}
