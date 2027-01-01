//! Where the keyboard goes in the "Start From" gallery when a form or a tile is gone, and what
//! the name form shows for a refused name.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ColorPatternModel, KeyboardModel, PatternGalleryUnit, PatternTile,
    click, element_holds_keyboard, exists, find, find_id, focus_path, holds_focus,
    keyboard_is_held, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle, Model};

use super::{button, foot_height, gallery, inside, rows, tab, tile};

/// Lets the watcher give a lost keyboard back and the tile take it.
fn settle_keyboard(ui: &PatternGalleryUnit) {
    // A form closed through the model is removed first, so that the watcher finds nothing held.
    pump(0);
    pump(150);
    pump(0);
    assert!(keyboard_is_held(ui), "{:?}", focus_path(ui));
}

/// Tabs until `label` holds the keyboard.
fn tab_until(ui: &PatternGalleryUnit, label: &str) {
    for _ in 0..16 {
        if element_holds_keyboard(ui, &button(ui, label)) {
            return;
        }
        keys(ui, "Tab");
    }
    panic!("Tab never reached {label}: {:?}", focus_path(ui));
}

fn abc(unreadable_b: bool) -> Vec<PatternTile> {
    vec![
        tile("A", "A"),
        PatternTile {
            unreadable: unreadable_b,
            ..tile("B", "B")
        },
        tile("C", "C"),
    ]
}

#[test]
fn escape_closes_the_name_field_and_then_the_gallery() {
    on_ui_thread(|| {
        for by_button in [false, true] {
            let (ui, calls, _) = gallery(vec![tile("Mine", "Mine")]);
            tab_until(&ui, "Save Current...");
            keys(&ui, "Space");
            if by_button {
                tab(&ui, 2);
                keys(&ui, "Space");
            } else {
                keys(&ui, "Escape");
            }
            settle_keyboard(&ui);
            keys(&ui, "Escape");
            assert_eq!(
                calls.take(),
                ["save_preset", "preset_name_cancelled", "close_gallery"],
                "by button {by_button}"
            );
        }
    });
}

/// What answers Space now.
fn space(ui: &PatternGalleryUnit, calls: &Calls<String>) -> Vec<String> {
    calls.clear();
    keys(ui, "Space");
    calls.take()
}

#[test]
fn the_keyboard_comes_home_to_the_tile_it_belongs_to() {
    on_ui_thread(|| {
        let delete_on = |ui: &PatternGalleryUnit, label: &str| {
            tab_until(ui, label);
            keys(ui, "Delete");
        };
        let confirm = |ui: &PatternGalleryUnit| click(&button(ui, "Delete"));
        for row in 1..=9 {
            let presets = if row == 7 {
                vec![tile("A", "A")]
            } else {
                abc(row == 9)
            };
            let (ui, calls, list) = gallery(presets);
            let expected = match row {
                1 => "typical_picked 0",
                2 => {
                    click(&button(&ui, "Save Current..."));
                    keys(&ui, "Escape");
                    "save_preset"
                }
                3 => {
                    click(&button(&ui, "Save Current..."));
                    ui.global::<ColorPatternModel>().set_preset_naming(false);
                    list.push(tile("New", "New"));
                    "save_preset"
                }
                4 => {
                    delete_on(&ui, "B");
                    keys(&ui, "Space");
                    "preset_picked 1"
                }
                5 => {
                    delete_on(&ui, "B");
                    confirm(&ui);
                    "preset_picked 1"
                }
                6 => {
                    delete_on(&ui, "C");
                    confirm(&ui);
                    "preset_picked 1"
                }
                7 => {
                    delete_on(&ui, "A");
                    confirm(&ui);
                    "save_preset"
                }
                8 => {
                    delete_on(&ui, "B");
                    keys(&ui, "Escape");
                    "preset_picked 1"
                }
                _ => {
                    tab_until(&ui, "B");
                    keys(&ui, "Space");
                    confirm(&ui);
                    "preset_picked 1"
                }
            };
            settle_keyboard(&ui);
            if row == 5 || row == 9 {
                let now = list.row_data(1).map(|tile| tile.label.to_string());
                assert_eq!(now.as_deref(), Some("C"), "row {row}");
            }
            assert_eq!(space(&ui, &calls), [expected], "row {row}");
        }
    });
}

#[test]
fn the_first_tile_takes_the_keyboard_in_every_kind_of_gallery() {
    on_ui_thread(|| {
        for (typical, templates, presets, expected) in [
            (true, true, true, "typical_picked 0"),
            (false, true, true, "template_picked 0"),
            (false, false, true, "preset_picked 0"),
            (false, false, false, "save_preset"),
        ] {
            let filled = if presets {
                vec![tile("Mine", "Mine")]
            } else {
                Vec::new()
            };
            let (ui, calls, _) = gallery(filled);
            let model = ui.global::<ColorPatternModel>();
            model.set_gallery_open(false);
            pump(0);
            if !typical {
                model.set_typical_tiles(rows(Vec::new()));
            }
            if !templates {
                model.set_template_tiles(rows(Vec::new()));
            }
            model.set_gallery_open(true);
            pump(0);
            assert_eq!(space(&ui, &calls), [expected]);
        }
    });
}

#[test]
fn a_tile_does_not_take_the_keyboard_from_an_open_bar() {
    on_ui_thread(|| {
        for question in [false, true] {
            let (ui, calls, _) = gallery(vec![tile("Mine", "Mine")]);
            let model = ui.global::<ColorPatternModel>();
            if question {
                model.invoke_preset_delete("Mine".into());
            } else {
                model.invoke_save_preset();
            }
            pump(0);
            let held = || {
                if question {
                    holds_focus(&ui, "PatternGallery::question_close")
                } else {
                    focus_path(&ui).iter().any(|name| name.contains("LineEdit"))
                }
            };
            ui.global::<KeyboardModel>().invoke_call_home();
            pump(0);
            pump(0);
            assert!(held(), "{question}: {:?}", focus_path(&ui));
            model.set_preset_tiles(rows(vec![tile("Other", "Other")]));
            pump(0);
            assert!(held(), "{question}: {:?}", focus_path(&ui));
            assert!(calls.take().iter().all(|call| !call.contains("picked")));
        }
    });
}

#[test]
fn the_name_form_shows_the_refusal_and_says_replace() {
    const TAKEN: &str = "A preset called 'Mine' exists already. Press Replace to overwrite it.";
    on_ui_thread(|| {
        let (ui, calls, _) = gallery(vec![tile("Mine", "Mine")]);
        let model = ui.global::<ColorPatternModel>();
        click(&button(&ui, "Save Current..."));
        pump(0);
        calls.clear();
        assert_eq!(
            button(&ui, "Save").accessible_description().as_deref(),
            Some("Keep the current layers under this name.")
        );
        assert!(!exists(&ui, TAKEN));
        assert!((foot_height(&ui) - 48.0).abs() < 0.5);

        model.set_preset_name_problem(TAKEN.into());
        model.set_preset_replaces(true);
        pump(0);
        assert!(exists(&ui, TAKEN));
        assert!(!exists(&ui, "Save"));
        assert_eq!(
            button(&ui, "Replace").accessible_description().as_deref(),
            Some("Overwrite the stored preset of this name. It cannot be undone.")
        );
        let text = find(&ui, AccessibleRole::Text, TAKEN);
        let foot = find_id(&ui, "PatternGallery::foot");
        assert!((foot.size().height - 54.0 - text.size().height).abs() < 0.5);
        assert!(inside(&text, &foot));
        assert!(text.absolute_position().y > button(&ui, "Replace").absolute_position().y);

        type_text(&ui, "s");
        assert_eq!(calls.take(), ["preset_name_edited"]);
        let committed = format!("preset_name_committed {}", model.get_preset_name());
        click(&button(&ui, "Replace"));
        assert_eq!(calls.take(), std::slice::from_ref(&committed));
        ui.global::<KeyboardModel>().invoke_call_home();
        pump(0);
        pump(0);
        keys(&ui, "Return");
        assert_eq!(calls.take(), [committed]);
    });
}
