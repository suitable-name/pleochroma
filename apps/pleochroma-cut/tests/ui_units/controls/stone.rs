//! The material chip and row: how the chip is pressed, and what both are called. The color tile,
//! the chip and the menu entry of the Stone tab: why they are greyed and what they announce.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, EdgesSectionUnit, EditorModel, ElementHandle, MaterialChipUnit,
    MaterialLineUnit, MaterialNamesUnit, ParametersModel, RenderEffectsModel, StoneControlsUnit,
    StoneKitUnit, ViewportModel, click, element_holds_keyboard, exists, find, find_id, keys,
    on_ui_thread, pump,
};
use slint::ComponentHandle;

use super::command_bar::point_away;

#[test]
fn the_chip_and_the_export_dialog_name_the_same_material() {
    on_ui_thread(|| {
        let ui = MaterialNamesUnit::new().expect("the unit is built");
        let viewport = ui.global::<ViewportModel>();
        let editor = ui.global::<EditorModel>();
        viewport.set_view_material_name("Sapphire".into());
        // Follows the design, color readout, a job's material, a preview, the name.
        for (follows, readout, job, preview, name) in [
            (true, "Sapphire (Yellow)", "", false, "Sapphire (Yellow)"),
            (true, "", "", true, "Sapphire"),
            (false, "Sapphire (Yellow)", "", false, "Sapphire"),
            (false, "Sapphire (Yellow)", "Ruby", true, "Ruby"),
        ] {
            viewport.set_render_color_targets_design(follows);
            viewport.set_job_material_name(job.into());
            viewport.set_viewport_material_linked(!preview);
            viewport.set_shows_editor_design(preview);
            editor.set_body_color_readout(readout.into());
            pump(0);
            let chip = format!("Material: {name}");
            let suffix = if preview {
                ", a preview, not the design's material"
            } else {
                ""
            };
            // Both finds fail the test when the name is not there.
            let _ = find(&ui, AccessibleRole::Button, &chip);
            let _ = find(&ui, AccessibleRole::Text, &format!("{chip}{suffix}"));
        }
    });
}

#[test]
fn a_material_chip_is_never_wider_than_300_px() {
    on_ui_thread(|| {
        let ui = MaterialNamesUnit::new().expect("the unit is built");
        let viewport = ui.global::<ViewportModel>();
        let editor = ui.global::<EditorModel>();
        let long = "x".repeat(60);
        for (name, show_ri, ri, width) in [
            ("Ruby", false, "1.762", 83.0_f32),
            ("Ruby", false, "", 83.0),
            ("Ruby", true, "1.762", 178.0),
            ("Ruby", true, "", 83.0),
            (long.as_str(), false, "", 300.0),
            (long.as_str(), true, "1.762", 300.0),
        ] {
            viewport.set_job_material_name(name.into());
            editor.set_effective_ri_text(ri.into());
            ui.set_show_ri(show_ri);
            pump(0);
            let measured = find_id(&ui, "MaterialNamesUnit::chip").size().width;
            assert!(
                (measured - width).abs() < 0.01,
                "{name} {show_ri} {ri:?}: {measured}"
            );
            assert_eq!(exists(&ui, "RI 1.762"), show_ri && !ri.is_empty());
        }
    });
}

#[test]
fn the_material_row_is_spoken_once() {
    on_ui_thread(|| {
        let ui = MaterialLineUnit::new().expect("the unit is built");
        let viewport = ui.global::<ViewportModel>();
        viewport.set_job_material_name("Sapphire".into());
        for (preview, label) in [
            (false, "Material: Sapphire"),
            (
                true,
                "Material: Sapphire, a preview, not the design's material",
            ),
        ] {
            viewport.set_viewport_material_linked(!preview);
            viewport.set_shows_editor_design(preview);
            pump(0);
            let _ = find(&ui, AccessibleRole::Text, label);
            for inner in [
                "Material",
                "Sapphire",
                "Preview: not the design's material",
            ] {
                assert!(!exists(&ui, inner), "{inner}");
            }
        }
    });
}

#[test]
fn an_open_section_is_announced_and_a_plain_entry_is_not() {
    on_ui_thread(|| {
        let ui = StoneKitUnit::new().expect("the unit is built");
        let clicked = Calls::<()>::default();
        let sink = clicked.sink();
        ui.on_clicked(move || sink(()));
        for (expandable, open) in [(true, false), (true, true), (false, false)] {
            ui.set_expandable(expandable);
            ui.set_open(open);
            pump(0);
            for id in ["StoneKitUnit::chip", "StoneKitUnit::entry"] {
                let element = find_id(&ui, id);
                assert_eq!(element.accessible_expandable(), Some(expandable), "{id}");
                if expandable {
                    assert_eq!(element.accessible_expanded(), Some(open), "{id}");
                }
            }
            let plain = find_id(&ui, "StoneKitUnit::plain");
            assert_eq!(plain.accessible_expandable(), Some(false));
        }
        let entry = find_id(&ui, "StoneKitUnit::entry");
        for _ in 0..3 {
            if element_holds_keyboard(&ui, &entry) {
                break;
            }
            keys(&ui, "Tab");
        }
        assert!(element_holds_keyboard(&ui, &entry));
        keys(&ui, "Space");
        assert_eq!(clicked.take().len(), 1);
    });
}

#[test]
fn a_greyed_tile_and_entry_show_their_reason() {
    on_ui_thread(|| {
        let ui = StoneControlsUnit::new().expect("the unit is built");
        let picked = Calls::<()>::default();
        let sink = picked.sink();
        ui.on_picked(move || sink(()));
        let clicked = Calls::<()>::default();
        let sink = clicked.sink();
        ui.on_clicked(move || sink(()));
        pump(0);
        let tile = find(&ui, AccessibleRole::RadioButton, "Blue");
        let entry = find(&ui, AccessibleRole::Button, "Entry");
        assert_eq!(tile.accessible_description().as_deref(), Some("Tile hint."));
        assert_eq!(entry.accessible_description().as_deref(), Some("Entry hint."));

        click(&tile);
        assert!(element_holds_keyboard(&ui, &tile), "a click gives the tile the keyboard");
        click(&entry);
        assert!(!element_holds_keyboard(&ui, &entry), "a click leaves the entry alone");
        keys(&ui, "Space");
        assert_eq!((picked.take().len(), clicked.take().len()), (2, 1));
        keys(&ui, "Tab");
        assert!(element_holds_keyboard(&ui, &entry));
        keys(&ui, "Space");
        assert_eq!((picked.take().len(), clicked.take().len()), (0, 1));

        ui.set_on(false);
        pump(0);
        assert_eq!(tile.accessible_description().as_deref(), Some("Tile reason."));
        assert_eq!(entry.accessible_description().as_deref(), Some("Entry reason."));
        click(&tile);
        click(&entry);
        keys(&ui, "Space");
        assert_eq!((picked.take().len(), clicked.take().len()), (0, 0));
    });
}

/// Presses `chip` in the way number `way`: a click, Space, Return, "A" or the accessible action.
fn press(ui: &MaterialChipUnit, chip: &ElementHandle, way: usize) {
    match way {
        0 => click(chip),
        1 => keys(ui, "Space"),
        2 => keys(ui, "Return"),
        3 => keys(ui, "A"),
        _ => chip.invoke_accessible_default_action(),
    }
    pump(0);
}

/// The note stands exactly while the view is Ray-Traced and the worn band has a width.
#[test]
fn abraded_edges_say_that_ray_traced_leaves_them_out() {
    const NOTE: &str = "Ray-Traced ignores Abraded Edges. Switch to Path-Traced to see them.";
    on_ui_thread(|| {
        let ui = EdgesSectionUnit::new().expect("the unit is built");
        let model = ui.global::<RenderEffectsModel>();
        // Width, Ray-Traced, note, second slider. The last row is the way back.
        for (width, ray, note, wear) in [
            (0.0_f32, false, false, false),
            (0.0, true, false, false),
            (0.02, false, false, true),
            (0.02, true, true, true),
            (0.0, true, false, false),
        ] {
            model.set_edge_width(width);
            ui.set_ray_traced(ray);
            pump(0);
            assert_eq!(exists(&ui, NOTE), note, "width {width}, ray {ray}");
            assert_eq!(exists(&ui, "Edge Wear"), wear, "width {width}, ray {ray}");
        }
    });
}

#[test]
fn a_material_chip_opens_the_stone_tab_unless_its_place_says_otherwise() {
    on_ui_thread(|| {
        let ui = MaterialChipUnit::new().expect("the unit is built");
        ui.global::<ViewportModel>()
            .set_job_material_name("Quartz".into());
        let own = Calls::<()>::default();
        let sink = own.sink();
        ui.on_own_pressed(move || sink(()));
        let parameters = ui.global::<ParametersModel>();
        pump(0);

        for (id, plain) in [("MaterialChipUnit::plain", true), ("MaterialChipUnit::own", false)] {
            let chip = find_id(&ui, id);
            assert_eq!(chip.accessible_role(), Some(AccessibleRole::Button));
            // Neither a click nor the action moves the keyboard; Tab goes to the next chip.
            for way in [0, 4, 1, 2, 3] {
                if way == 1 {
                    point_away(&ui);
                    keys(&ui, "Tab");
                }
                parameters.invoke_show_panel(0);
                pump(600);
                press(&ui, &chip, way);
                let stone = plain && way != 3;
                assert_eq!(parameters.get_tiers_shown(), !stone, "{id}: way {way}");
                if stone {
                    assert_eq!(parameters.get_active_tab(), 0, "{id}: way {way}");
                }
            }
            assert_eq!(own.take().len(), if plain { 0 } else { 4 }, "{id}");
        }
    });
}
