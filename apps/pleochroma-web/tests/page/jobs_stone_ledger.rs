//! The evidence ledger's page tests of the browser's job lanes and Stone tab, of the view
//! tabs under a lesson and of a custom material's yield readout.

use std::collections::BTreeMap;

use pleochroma_cut_core::{Design, MaterialSelection, StoneRenderEffects};
use pleochroma_editor::guide::{
    Group, GuideCatalog, WebLibrary,
    viewing_events::{
        STONE_EDGE_ROUNDING_CHANGED, STONE_GIRDLE_FROSTED_CHANGED, STONE_HAZE_CHANGED,
    },
};
use pleochroma_web::{
    AppModel, DesignSettingsModel, GuideModel, InspectorModel, MaterialReferenceModel,
    PreferencesModel, StoneModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    custom_material_store::encode,
    jobs::Lane,
    protocol::{ToWorker, WorkerRole},
    scene::{FinishSpec, SceneSpec},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, center_points_design, design_text, file_text, open},
    job_keys::{hold_a_sweep, orbit, sapphire},
    material_editor::{
        material, open_editor, pick_material, press_button, put_raw, rename, stored,
    },
    render_owner::{assert_live_again, finish_export, newest_scene, start_export},
    stone_tab::{MATERIAL_STEP, design, show_stone_tab, type_width, undo_steps},
};

/// The inspector's Preform tab.
const PREFORM: i32 = 1;
/// The inspector's Stone tab.
const STONE: i32 = 5;
/// What Simple says where a parked setting is in use.
const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";

/// A window tall enough for the whole Stone tab.
fn tall(page: &Page) {
    page.resize(1600, 2400);
}

/// The center-point design on `material`.
fn on_material(material: MaterialSelection) -> Design {
    let mut design = center_points_design(41.0);
    design.material = material;
    design
}

/// The built-in material `name`.
fn named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::default()
    }
}

/// The material card shows the design's material name, family, effective RI and
/// critical angle, its menu opens the Material Reference on that material, and a design
/// without a material reads "No material". Fails when the card is not pushed from the design,
/// when it keeps the last design's texts or when the menu item opens another page.
#[test]
fn the_stone_tab_card_reads_the_designs_material() {
    Browser::new().page(|page| {
        tall(page);
        let overridden = MaterialSelection {
            refractive_index_override: Some(1.8),
            ..named("Sapphire")
        };
        open(page, &file_text(&on_material(overridden)));
        show_stone_tab(page);
        let stone = page.ui().global::<StoneModel>();
        let materials = stone.get_material_options().row_count();
        assert_eq!(stone.get_material_name(), "Sapphire");
        assert!(stone.get_family_text().contains("uniaxial"));
        assert!(page.has(&stone.get_family_text()));
        assert!(page.has("Effective Refractive Index 1.8000"));
        // asin(1 / 1.8) is 33.749 degrees.
        assert!(page.has("Critical Angle 33.75\u{b0}"));

        page.click_control("Material Menu");
        page.click_control("Material Reference...");
        let reference = page.ui().global::<MaterialReferenceModel>();
        assert!(reference.get_is_open());
        assert_eq!(reference.get_detail_name(), "Sapphire");
        assert!(!stone.get_menu_open());
        reference.set_is_open(false);
        page.settle();

        open(page, &file_text(&on_material(MaterialSelection::none())));
        show_stone_tab(page);
        assert_eq!(stone.get_material_name(), "No material");
        assert_eq!(stone.get_family_text(), "");
        assert!(page.has("No material"));
        assert_eq!(stone.get_material_options().row_count(), materials);
    });
}

/// Design Settings points at the Stone tab; its button closes the dialog and shows
/// the tab. Fails when the button is not connected or leaves the dialog open.
#[test]
fn design_settings_sends_the_material_to_the_stone_tab() {
    Browser::new().page(|page| {
        tall(page);
        open(page, &center_points(41.0));
        page.show_inspector_tab(PREFORM);
        let dialog = page.ui().global::<DesignSettingsModel>();
        dialog.set_open(true);
        page.settle();

        page.click_control("Edit in Stone Tab");

        assert!(!dialog.get_open());
        assert_eq!(page.ui().global::<InspectorModel>().get_tab(), STONE);
        assert!(page.has("Material Menu"));
    });
}

/// Simple parks RI Override in the Material Menu and says so while the design uses
/// one; Advanced shows the item. Fails when Simple draws the item or hides an override in use
/// without a word.
#[test]
fn simple_parks_the_ri_override_and_says_it_is_in_use() {
    Browser::new().page(|page| {
        tall(page);
        let preferences = page.ui().global::<PreferencesModel>();
        preferences.set_simple_mode(true);
        open(page, &file_text(&on_material(named("Sapphire"))));
        show_stone_tab(page);
        assert_eq!(page.count(NOTE), 0);

        let overridden = MaterialSelection {
            refractive_index_override: Some(1.8),
            ..named("Sapphire")
        };
        open(page, &file_text(&on_material(overridden)));
        show_stone_tab(page);
        page.click_control("Material Menu");
        assert_eq!(page.control_enabled("RI Override"), None);
        assert_eq!(page.count(NOTE), 1);

        preferences.set_simple_mode(false);
        page.settle();
        assert_eq!(page.control_enabled("RI Override"), Some(true));
    });
}

/// A color-zoned design grays every color tile out, says why and takes no pick; a
/// one-material design keeps them usable. Fails when the zoned rule does not reach the tiles.
#[test]
fn a_zoned_design_grays_the_color_tiles() {
    Browser::new().page(|page| {
        tall(page);
        open(page, &file_text(&on_material(named("Ametrine"))));
        show_stone_tab(page);
        let stone = page.ui().global::<StoneModel>();
        let first = stone.get_color_options().row_data(0).expect("a tile");
        assert!(!stone.get_color_enabled());
        assert_eq!(page.control_enabled(&first), Some(false));
        assert!(page.has(
            "This material's color comes from its zones. Use Color Pattern below to change \
             this stone's zones."
        ));
        page.click_control(&first);
        assert_eq!(undo_steps(page), 0);

        open(page, &file_text(&on_material(named("Sapphire"))));
        show_stone_tab(page);
        let first = stone.get_color_options().row_data(0).expect("a tile");
        assert_eq!(page.control_enabled(&first), Some(true));
    });
}

/// The Stone tab's Girdle Width shares the Preform tab's text, and the sentence
/// under it says whether that text is applied. Fails when the field has its own scratch text
/// or the sentence reads the scratch text instead of the design.
#[test]
fn the_width_status_follows_the_field_and_the_design() {
    Browser::new().page(|page| {
        tall(page);
        open(page, &center_points(41.0));
        show_stone_tab(page);
        let inspector = page.ui().global::<InspectorModel>();
        assert!(
            page.has("Not set in the design: colors are shown for 7 mm. Type a width to set it.")
        );

        type_width(page, "6.5");
        assert_eq!(inspector.get_girdle_diameter_mm(), "6.5");
        assert!(page.has("Not applied yet: press Enter or leave the field."));
        assert_eq!(design(page).girdle_diameter_mm, None);

        page.press("Return");
        assert_eq!(design(page).girdle_diameter_mm, Some(6.5));
        assert!(page.has("Saved in the design: 6.5000 mm. A larger stone looks deeper in color."));
    });
}

/// With no Worker to be had, the color editor solves its rows on the page. Fails
/// when a failed lane job leaves the editor matching for ever.
#[test]
fn the_color_editor_solves_on_the_page_when_no_worker_starts() {
    Browser::new().page(|page| {
        tall(page);
        open(page, &file_text(&on_material(named("Sapphire"))));
        page.wait_ms(600);
        page.workers().finish_solves();
        page.wait_ms(1000);
        page.workers().finish_solves();
        // No Worker can be had from here on: none starts, and those there are die.
        page.workers().refuse_spawns(Some("refused by the test"));
        for worker in page.workers().alive() {
            if worker.role == Some(WorkerRole::Solve) {
                page.workers().crash(worker.id, "gone");
            }
        }
        page.settle();
        show_stone_tab(page);
        let stone = page.ui().global::<StoneModel>();
        let custom = stone
            .get_color_options()
            .iter()
            .last()
            .expect("the Custom entry");

        page.click_control(&custom);

        assert_eq!(page.running_job(Lane::Figures), None);
        assert!(stone.get_lch_has_solution());
        assert_ne!(stone.get_lch_badge_text(), "Matching...");
    });
}

/// The stone effects of the reset test.
fn all_effects() -> StoneRenderEffects {
    StoneRenderEffects {
        inclusion_sigma_s: 0.4,
        edge_rounding_radius: 0.01,
        girdle_frosted: true,
        ..StoneRenderEffects::default()
    }
}

/// Reset This Tab asks first; Cancel keeps the effects, Confirm puts every effect
/// back as one undo step, says so, leaves material and width alone and reports no lesson
/// event. Fails when the first press resets, when Cancel does, or when the reset is not one
/// step.
#[test]
fn reset_this_tab_asks_first_and_is_one_undo_step() {
    Browser::new().page(|page| {
        tall(page);
        let mut start = on_material(named("Sapphire"));
        start.girdle_diameter_mm = Some(6.5);
        start.render_effects = all_effects();
        open(page, &file_text(&start));
        let original = design_text(page);
        page.enter_lesson_step(MATERIAL_STEP.0, MATERIAL_STEP.1);
        show_stone_tab(page);

        page.click_control("Reset This Tab");
        assert!(page.has("Reset Stone?"));
        assert_eq!(design_text(page), original);
        // A toast lies over the tab's footer: it is sent away first, as a cutter would.
        page.click("Dismiss the message");
        page.click_control("Cancel");
        assert!(!page.has("Reset Stone?"));
        assert_eq!(design_text(page), original);
        assert_eq!(undo_steps(page), 0);

        page.click_control("Reset This Tab");
        page.click_control("Confirm");
        let reset = design(page);
        assert_eq!(reset.render_effects, StoneRenderEffects::default());
        assert_eq!(reset.material, start.material);
        assert_eq!(reset.girdle_diameter_mm, Some(6.5));
        assert_eq!(undo_steps(page), 1);
        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.kind == "info" && toast.message == "Stone effects reset.")
        );
        for event in [
            STONE_HAZE_CHANGED,
            STONE_GIRDLE_FROSTED_CHANGED,
            STONE_EDGE_ROUNDING_CHANGED,
        ] {
            assert!(
                !page.lesson_events().iter().any(|seen| seen == event),
                "{event}"
            );
        }

        // Nothing is left to reset: no second step.
        page.click_control("Reset This Tab");
        page.click_control("Confirm");
        assert_eq!(undo_steps(page), 1);

        page.ui().global::<GuideModel>().set_open(false);
        page.settle();
        page.click("Undo");
        assert_eq!(design_text(page), original);
    });
}

/// The newest scene waiting in a render Worker, with its id.
fn newest_spec(page: &Page) -> (u64, SceneSpec) {
    let workers = page.workers();
    let _ = workers.boot();
    let scenes: BTreeMap<u64, SceneSpec> = workers
        .alive()
        .into_iter()
        .flat_map(|worker| workers.inbox(worker.id))
        .filter_map(|message| match message {
            ToWorker::SetScene { scene_id, spec }
            | ToWorker::SetGeometryScene { scene_id, spec, .. } => Some((scene_id, spec)),
            _ => None,
        })
        .collect();
    scenes
        .into_iter()
        .next_back()
        .expect("a scene waits in a Worker")
}

/// The Frosted Girdle switch and the two effect sliders each edit the design and the
/// live view gets a new scene with that effect at once. Fails when an edit that moves no mast
/// leaves the picture as it was.
#[test]
fn a_stone_effect_edit_reaches_the_live_scene() {
    Browser::new().page(|page| {
        tall(page);
        open(page, &center_points(41.0));
        page.click("Render");
        show_stone_tab(page);
        let stone = page.ui().global::<StoneModel>();
        stone.set_edges_folded(false);
        page.wait_ms(100);
        let (plain_id, plain) = newest_spec(page);
        assert_ne!(plain.finishes, FinishSpec::FrostedGirdle);

        page.click_control("Frosted Girdle");
        page.wait_ms(100);
        let (frosted_id, frosted) = newest_spec(page);
        assert!(design(page).render_effects.girdle_frosted);
        assert_eq!(undo_steps(page), 1);
        assert!(frosted_id > plain_id);
        assert_eq!(frosted.finishes, FinishSpec::FrostedGirdle);

        page.click_id("TipSlider::tip-slider");
        page.wait_ms(100);
        let radius = design(page).render_effects.edge_rounding_radius;
        let (rounded_id, rounded) = newest_spec(page);
        assert!(radius > 0.0 && rounded_id > frosted_id);
        let traced = f64::from(rounded.material.overrides.edge_rounding_radius);
        assert!((traced - radius).abs() < 1e-6, "{traced} {radius}");

        stone.set_edges_folded(true);
        stone.set_clarity_folded(false);
        page.settle();
        page.click_id("TipSlider::tip-slider");
        page.wait_ms(100);
        let haze = design(page).render_effects.inclusion_sigma_s;
        let (cloudy_id, cloudy) = newest_spec(page);
        assert!(haze > 0.0 && cloudy_id > rounded_id);
        let traced = f64::from(cloudy.material.overrides.inclusion_sigma_s);
        assert!((traced - haze).abs() < 1e-6, "{traced} {haze}");
    });
}

/// While an Export PNG holds the pool, moving the camera sets no scene; after it the
/// live view renders again. Fails when the live view writes a leased pool.
#[test]
fn the_live_view_waits_while_an_export_holds_the_pool() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.click("Render");
        page.wait_ms(600);
        let (export_scene, export_size) = start_export(page);

        orbit(page, 0.3, 1.2);

        assert_eq!(newest_scene(page).0, export_scene);
        finish_export(page);
        assert_live_again(page, export_scene, export_size);
    });
}

/// A job on a lane pauses nothing: the live view takes a new scene while a sweep
/// computes. Fails when the live render pauses for Worker jobs.
#[test]
fn a_held_sweep_leaves_the_live_view_rendering() {
    Browser::new().page(|page| {
        hold_a_sweep(page, &sapphire());
        let (before, _) = newest_scene(page);

        orbit(page, 0.3, 1.2);

        assert!(!page.render_pool_leased());
        assert!(newest_scene(page).0 > before);
    });
}

/// No step of any lesson the browser offers locks or disables the Render, Solid or
/// Diagram tab or its Alt shortcut. One step of each distinct set of allowed groups is
/// entered. Fails when a step's locks reach a view tab.
#[test]
fn no_lesson_step_locks_a_view_tab() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let guides = GuideCatalog::new().web_guides(WebLibrary::Available);
        let view = || page.ui().global::<AppModel>().get_view_tab();
        let mut entered: Vec<Vec<Group>> = Vec::new();
        for guide in &guides {
            for (index, step) in guide.steps.iter().enumerate() {
                if entered.contains(&step.allow) {
                    continue;
                }
                entered.push(step.allow.clone());
                page.enter_lesson_index(guide, index);
                let id = &guide.id;
                for (label, tab) in [("Solid", 1), ("Diagram", 2), ("Render", 0)] {
                    assert_eq!(page.control_enabled(label), Some(true), "{id} {index}");
                    page.click_control(label);
                    assert_eq!(view(), tab, "{label} at step {index} of {id}");
                }
                for (chord, tab) in [("Alt+2", 1), ("Alt+3", 2), ("Alt+1", 0)] {
                    page.press(chord);
                    assert_eq!(view(), tab, "{chord} at step {index} of {id}");
                }
            }
        }
        assert!(entered.len() > 1, "the lessons lock different groups");
    });
}

/// The Preform tab's specific gravity and carat texts, as the model holds them and as the
/// page draws them.
fn yield_readout(page: &Page) -> (String, String) {
    page.show_inspector_tab(PREFORM);
    page.wait_ms(300);
    page.workers().finish_solves();
    let readout = page.ui().global::<InspectorModel>().get_readout();
    let gravity = readout.specific_gravity_used.to_string();
    let carat = readout.carat_weight.to_string();
    assert!(page.has(&format!("Specific Gravity Used: {gravity}")));
    assert!(page.has(&format!("Est. Carat Weight: {carat}")));
    (gravity, carat)
}

/// The number of a carat text.
fn carats(text: &str) -> f64 {
    text.strip_suffix(" ct (est.)")
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("no carat estimate: {text:?}"))
}

/// The yield readout of a design in a custom material with a girdle width shows the
/// material's recorded specific gravity and a carat weight; both stay with the material
/// through an edit in the Material Editor, follow a pick of another material and come back
/// with Undo. Fails when the readout rates against the built-in materials only.
#[test]
fn the_preform_readout_shows_a_custom_materials_gravity_and_carat() {
    let mut garnet = material("My Garnet", 1.76);
    garnet.record.specific_gravity = Some(3.9);
    let garnet = encode(&garnet);
    let mut browser = Browser::new();
    browser.page(|_| put_raw("My Garnet", &garnet));
    browser.page(|page| {
        tall(page);
        let mut start = on_material(named("My Garnet"));
        start.girdle_diameter_mm = Some(6.5);
        open(page, &file_text(&start));
        page.ui()
            .global::<PreferencesModel>()
            .set_simple_mode(false);

        let (gravity, carat) = yield_readout(page);
        assert_eq!(gravity, "3.900");
        assert!(carats(&carat) > 0.0);

        open_editor(page);
        rename(page, "My Garnet 2");
        press_button(page, "apply-button");
        assert_eq!(design(page).material.name.as_deref(), Some("My Garnet 2"));
        let kept = stored(page, "My Garnet 2").expect("saved");
        assert_eq!(kept.record.specific_gravity, Some(3.9));
        assert_eq!(yield_readout(page), (gravity, carat.clone()));

        pick_material(page, "Diamond");
        let (diamond, heavier) = yield_readout(page);
        assert_eq!(diamond, "3.520");
        // The same stone, so the weight goes with the specific gravity.
        assert!((carats(&heavier) - carats(&carat) * 3.52 / 3.9).abs() < 2e-4);

        page.click("Undo");
        assert_eq!(yield_readout(page), ("3.900".to_owned(), carat));
    });
}
