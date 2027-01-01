//! The bars above the stage and the "Start From" gallery of the Color Pattern window.

use std::{cell::RefCell, rc::Rc};

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ColorPatternModel, ElementHandle, KeyboardHolder, KeyboardModel,
    PatternBarsUnit, PatternGalleryUnit, PatternTile, click, click_at, element_holds_keyboard,
    exists, exists_id, find, find_id, focus_path, holds_focus, keyboard_is_held, keys,
    on_ui_thread, pump, type_text, wheel,
};
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition, Model, ModelRc, VecModel};

mod keyboard;

const LOST: &str = "The stone or its material changed.";

#[test]
fn the_bar_names_the_loss_and_opens_the_presets() {
    on_ui_thread(|| {
        let ui = PatternBarsUnit::new().expect("the unit is built");
        let model = ui.global::<ColorPatternModel>();
        let calls = Calls::<&str>::default();
        let (open, save) = (calls.sink(), calls.sink());
        model.on_open_gallery(move || open("open_gallery"));
        model.on_save_preset(move || save("save_preset"));
        let sentence = format!("{LOST} Keep this pattern as a preset to use it there.");

        model.set_target_lost(LOST.into());
        pump(0);
        assert!(exists(&ui, &sentence));
        click(&find(&ui, AccessibleRole::Button, "Keep as Preset..."));
        assert_eq!(calls.take(), ["open_gallery", "save_preset"]);

        model.set_confirm_discard(true);
        pump(0);
        assert!(!exists(&ui, &sentence));
        model.set_confirm_discard(false);
        model.set_target_lost("".into());
        pump(0);
        assert!(!exists(&ui, &sentence));
    });
}

#[test]
fn the_note_strip_shows_and_elides_the_note() {
    on_ui_thread(|| {
        let ui = PatternBarsUnit::new().expect("the unit is built");
        let model = ui.global::<ColorPatternModel>();
        for length in [60, 300] {
            let sentence = "a".repeat(length);
            model.set_session_note(sentence.as_str().into());
            pump(0);
            assert!(exists(&ui, &sentence), "{length}");
            let strip = find_id(&ui, "PatternBarsUnit::note").size();
            assert!((strip.height - 28.0).abs() < 0.5, "{length}: {strip:?}");
            assert!((strip.width - 900.0).abs() < 0.5, "{length}: {strip:?}");
        }
        let sentence = "a".repeat(300);
        model.set_session_note("".into());
        pump(0);
        assert!(!exists(&ui, &sentence));
    });
}

/// Answers `KeyboardModel.holder` of the unit.
fn answer_keyboard(ui: &PatternGalleryUnit) {
    let weak = ui.as_weak();
    ui.global::<KeyboardModel>()
        .on_holder(move || match weak.upgrade() {
            Some(ui) if keyboard_is_held(&ui) => {
                if focus_path(&ui).iter().any(|name| name.contains("LineEdit")) {
                    KeyboardHolder::Line
                } else {
                    KeyboardHolder::Control
                }
            }
            _ => KeyboardHolder::Nothing,
        });
}

fn tile(label: &str, key: &str) -> PatternTile {
    PatternTile {
        id: format!("t:{label}").into(),
        label: label.into(),
        key: key.into(),
        ..PatternTile::default()
    }
}

fn rows(tiles: Vec<PatternTile>) -> ModelRc<PatternTile> {
    ModelRc::new(VecModel::from(tiles))
}

/// Ends everything the gallery has open, as the session does.
fn end_gallery(model: &ColorPatternModel<'_>) {
    model.set_gallery_open(false);
    model.set_preset_naming(false);
    model.set_preset_delete_prompt("".into());
}

/// Hands the model of the unit to `play`, while the unit is alive.
fn played(weak: &slint::Weak<PatternGalleryUnit>, play: impl FnOnce(&ColorPatternModel<'_>)) {
    if let Some(ui) = weak.upgrade() {
        play(&ui.global::<ColorPatternModel>());
    }
}

/// The open gallery with `presets`. Every callback is logged and answered as Rust does.
fn gallery(
    presets: Vec<PatternTile>,
) -> (PatternGalleryUnit, Calls<String>, Rc<VecModel<PatternTile>>) {
    let ui = PatternGalleryUnit::new().expect("the unit is built");
    answer_keyboard(&ui);
    let calls = Calls::<String>::default();
    let list = Rc::new(VecModel::from(presets));
    let model = ui.global::<ColorPatternModel>();
    model.set_typical_section("Typical for Tourmaline".into());
    model.set_typical_tiles(rows(vec![tile("Watermelon", "")]));
    model.set_template_tiles(rows(vec![tile("Uniform", ""), tile("Banded", "")]));
    model.set_preset_tiles(ModelRc::from(Rc::clone(&list)));

    let (log, weak) = (calls.sink(), ui.as_weak());
    model.on_typical_picked(move |at| {
        log(format!("typical_picked {at}"));
        played(&weak, end_gallery);
    });
    let (log, weak) = (calls.sink(), ui.as_weak());
    model.on_template_picked(move |at| {
        log(format!("template_picked {at}"));
        played(&weak, end_gallery);
    });
    let (log, weak) = (calls.sink(), ui.as_weak());
    model.on_preset_picked(move |at| {
        log(format!("preset_picked {at}"));
        played(&weak, end_gallery);
    });
    let (log, weak) = (calls.sink(), ui.as_weak());
    model.on_close_gallery(move || {
        log("close_gallery".to_owned());
        played(&weak, end_gallery);
    });
    let (log, weak) = (calls.sink(), ui.as_weak());
    model.on_save_preset(move || {
        log("save_preset".to_owned());
        played(&weak, |model| {
            model.set_preset_naming(true);
            model.set_preset_name("Watermelon 1".into());
            model.set_preset_delete_prompt("".into());
        });
    });
    let log = calls.sink();
    model.on_preset_name_committed(move |name| log(format!("preset_name_committed {name}")));
    let log = calls.sink();
    model.on_preset_name_edited(move || log("preset_name_edited".to_owned()));
    let (log, weak) = (calls.sink(), ui.as_weak());
    model.on_preset_name_cancelled(move || {
        log("preset_name_cancelled".to_owned());
        played(&weak, |model| model.set_preset_naming(false));
    });
    answer_delete(&ui, &calls, &list);

    model.set_gallery_open(true);
    pump(0);
    (ui, calls, list)
}

/// The answers of the delete question: the question, the delete of the row asked about and the
/// way out.
fn answer_delete(ui: &PatternGalleryUnit, calls: &Calls<String>, list: &Rc<VecModel<PatternTile>>) {
    let model = ui.global::<ColorPatternModel>();
    let asked = Rc::new(RefCell::new(String::new()));
    let (log, weak, key_asked) = (calls.sink(), ui.as_weak(), Rc::clone(&asked));
    model.on_preset_delete(move |key| {
        log(format!("preset_delete {key}"));
        key.as_str().clone_into(&mut key_asked.borrow_mut());
        played(&weak, |model| {
            let prompt = format!("Delete the preset '{key}'? It cannot be undone.");
            model.set_preset_delete_prompt(prompt.into());
            model.set_preset_delete_allowed(true);
            model.set_preset_naming(false);
        });
    });
    let (log, weak, shown) = (calls.sink(), ui.as_weak(), Rc::clone(list));
    model.on_preset_delete_confirmed(move || {
        log("preset_delete_confirmed".to_owned());
        let key = asked.borrow().clone();
        let at = (0..shown.row_count())
            .find(|&at| shown.row_data(at).is_some_and(|row| row.key.as_str() == key));
        if let Some(at) = at {
            shown.remove(at);
        }
        played(&weak, |model| model.set_preset_delete_prompt("".into()));
    });
    let (log, weak) = (calls.sink(), ui.as_weak());
    model.on_preset_delete_cancelled(move || {
        log("preset_delete_cancelled".to_owned());
        played(&weak, |model| model.set_preset_delete_prompt("".into()));
    });
}

fn button(ui: &PatternGalleryUnit, label: &str) -> ElementHandle {
    find(ui, AccessibleRole::Button, label)
}

/// The point `dx`, `dy` from the top left corner of `element`.
fn corner(element: &ElementHandle, dx: f32, dy: f32) -> (f32, f32) {
    let at = element.absolute_position();
    (at.x + dx, at.y + dy)
}

/// Clicks `dx`, `dy` from the top left corner of the tile `label`.
fn click_tile(ui: &PatternGalleryUnit, label: &str, dx: f32, dy: f32) {
    let (x, y) = corner(&button(ui, label), dx, dy);
    click_at(ui, x, y);
}

fn hover(ui: &PatternGalleryUnit, label: &str) {
    let element = button(ui, label);
    let (x, y) = corner(
        &element,
        element.size().width / 2.0,
        element.size().height / 2.0,
    );
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
    pump(0);
}

fn tab(ui: &PatternGalleryUnit, times: usize) {
    for _ in 0..times {
        keys(ui, "Tab");
    }
}

#[test]
fn a_click_on_a_tiles_name_picks_it() {
    on_ui_thread(|| {
        for (label, dy_from_bottom, expected) in [
            ("Banded", true, "template_picked 1"),
            ("Watermelon", false, "typical_picked 0"),
        ] {
            let (ui, calls, _) = gallery(vec![tile("Mine", "Mine")]);
            let behind = Calls::<()>::default();
            let sink = behind.sink();
            ui.on_behind_pressed(move || sink(()));
            let element = button(&ui, label);
            let size = element.size();
            let dy = if dy_from_bottom {
                size.height - 10.0
            } else {
                40.0
            };
            click_tile(&ui, label, size.width / 2.0, dy);
            assert_eq!(calls.take(), [expected]);
            assert!(!ui.global::<ColorPatternModel>().get_gallery_open());
            assert_eq!(behind.take(), [] as [(); 0]);
        }
    });
}

#[test]
fn an_empty_spot_of_the_gallery_does_nothing() {
    on_ui_thread(|| {
        let (ui, calls, _) = gallery(vec![tile("Mine", "Mine")]);
        let behind = Calls::<()>::default();
        let wheeled = Calls::<()>::default();
        let (pressed, scrolled) = (behind.sink(), wheeled.sink());
        ui.on_behind_pressed(move || pressed(()));
        ui.on_behind_wheeled(move || scrolled(()));
        click(&button(&ui, "Save Current..."));
        type_text(&ui, "Rim");
        // Every typed letter is told, so that a refusal of the old name can go.
        assert_eq!(
            calls.take(),
            [
                "save_preset",
                "preset_name_edited",
                "preset_name_edited",
                "preset_name_edited",
            ]
        );

        let card = find_id(&ui, "PatternGallery::card");
        let (at, size) = (card.absolute_position(), card.size());
        let uniform = button(&ui, "Uniform");
        let (beside, below) = (uniform.absolute_position(), uniform.size().width);
        for (x, y) in [
            (at.x + 30.0, at.y + 28.0),
            (beside.x + below + 4.0, beside.y + 30.0),
            (at.x + 6.0, at.y + size.height - 10.0),
            (at.x + size.width - 120.0, at.y + 28.0),
        ] {
            click_at(&ui, x, y);
            pump(600);
            let model = ui.global::<ColorPatternModel>();
            assert!(model.get_gallery_open(), "{x} {y}");
            assert!(model.get_preset_naming(), "{x} {y}");
            assert_eq!(model.get_preset_name(), "Rim", "{x} {y}");
            assert_eq!(calls.take(), [] as [String; 0], "{x} {y}");
            assert_eq!(behind.take(), [] as [(); 0], "{x} {y}");
        }
        wheel(&card, -60.0);
        assert_eq!(wheeled.take(), [] as [(); 0]);
    });
}

#[test]
fn escape_and_a_click_beside_the_card_close_one_thing_at_a_time() {
    on_ui_thread(|| {
        for escape in [true, false] {
            for (prompt, naming, expected) in [
                ("Q", true, "preset_delete_cancelled"),
                ("", true, "preset_name_cancelled"),
                ("", false, "close_gallery"),
            ] {
                let (ui, calls, _) = gallery(vec![tile("Mine", "Mine")]);
                let model = ui.global::<ColorPatternModel>();
                model.set_preset_delete_prompt(prompt.into());
                model.set_preset_naming(naming);
                pump(0);
                if escape {
                    keys(&ui, "Escape");
                } else {
                    click_at(&ui, 10.0, 770.0);
                }
                assert_eq!(calls.take(), [expected], "escape {escape}");
            }
        }

        let (ui, calls, _) = gallery(Vec::new());
        let behind = Calls::<String>::default();
        let sink = behind.sink();
        ui.on_behind_key(move |text| sink(text.to_string()));
        ui.global::<KeyboardModel>().invoke_call_home();
        pump(0);
        assert!(keyboard_is_held(&ui));
        for chord in ["Alt+Up", "Ctrl+Z"] {
            keys(&ui, chord);
        }
        assert_eq!(calls.take(), [] as [String; 0]);
        assert_eq!(behind.take(), [] as [String; 0]);
        // The keyboard is back on the first tile, which Return picks.
        keys(&ui, "Return");
        assert_eq!(calls.take(), ["typical_picked 0"]);
        assert_eq!(behind.take(), [] as [String; 0]);
    });
}

#[test]
fn a_tile_answers_its_keys_and_its_cross() {
    on_ui_thread(|| {
        let open = || {
            let (ui, calls, _) = gallery(vec![tile("Mine", "Mine")]);
            let behind = Calls::<String>::default();
            let sink = behind.sink();
            ui.on_behind_key(move |text| sink(text.to_string()));
            (ui, calls, behind)
        };

        let (ui, calls, _) = open();
        button(&ui, "Mine").invoke_accessible_default_action();
        pump(0);
        assert_eq!(calls.take(), ["preset_picked 0"]);

        for (tabs, chord, expected) in [
            (3, "Space", Some("preset_picked 0")),
            (3, "Return", Some("preset_picked 0")),
            (3, "Delete", Some("preset_delete Mine")),
            (3, "A", None),
            (2, "Delete", None),
        ] {
            let (ui, calls, behind) = open();
            tab(&ui, tabs);
            keys(&ui, chord);
            let expected: Vec<String> = expected.into_iter().map(str::to_owned).collect();
            assert_eq!(calls.take(), expected, "{tabs} tabs, {chord}");
            assert_eq!(behind.take(), [] as [String; 0], "{tabs} tabs, {chord}");
        }

        let (ui, calls, _) = open();
        hover(&ui, "Mine");
        let cross = button(&ui, "Delete preset Mine");
        assert_eq!(cross.accessible_enabled(), Some(true));
        click(&cross);
        assert_eq!(calls.take(), ["preset_delete Mine"]);

        let (ui, calls, _) = open();
        click_tile(&ui, "Mine", 14.0, 14.0);
        assert_eq!(calls.take(), ["preset_delete Mine"]);

        let (ui, calls, _) = open();
        click_tile(&ui, "Banded", 14.0, 14.0);
        assert_eq!(calls.take(), ["template_picked 1"]);
    });
}

#[test]
fn save_current_is_a_tile_like_the_others() {
    on_ui_thread(|| {
        const LABEL: &str = "Save Current...";
        let (ui, calls, _) = gallery(vec![tile("Mine", "Mine")]);
        let save = button(&ui, LABEL);
        assert_eq!(
            save.accessible_description().as_deref(),
            Some("Keep the current layers under a name, to use again on other materials.")
        );
        let size = save.size();
        click_tile(&ui, LABEL, size.width / 2.0, size.height - 10.0);
        assert_eq!(calls.take(), ["save_preset"]);

        let (ui, calls, _) = gallery(vec![tile("Mine", "Mine")]);
        tab(&ui, 4);
        keys(&ui, "Space");
        assert_eq!(calls.take(), ["save_preset"]);
    });
}

#[test]
fn the_card_stays_in_the_window() {
    on_ui_thread(|| {
        for (window, anchor, presets, place) in [
            ((1120.0, 780.0), 200.0, 1, (200.0, 56.0, 534.0)),
            ((1120.0, 780.0), 0.0, 1, (12.0, 56.0, 534.0)),
            ((1120.0, 780.0), 900.0, 1, (508.0, 56.0, 534.0)),
            ((960.0, 640.0), 200.0, 12, (200.0, 56.0, 572.0)),
            ((600.0, 640.0), 200.0, 1, (12.0, 56.0, 534.0)),
        ] {
            let tiles = (0..presets)
                .map(|at| tile(&format!("P{at}"), &format!("P{at}")))
                .collect();
            let (ui, _, _) = gallery(tiles);
            ui.set_anchor(anchor);
            pleochroma_cut_ui_units::resize!(ui, window.0, window.1);
            pump(0);
            let card = find_id(&ui, "PatternGallery::card");
            let (at, size) = (card.absolute_position(), card.size());
            let found = (at.x, at.y, size.height);
            assert!(
                (found.0 - place.0).abs() < 0.5
                    && (found.1 - place.1).abs() < 0.5
                    && (found.2 - place.2).abs() < 0.5,
                "{window:?} {anchor}: {found:?}"
            );
        }
    });
}

/// Ametrine (built in), Mine (saved) and Broken (unreadable), with the Tab presses that bring
/// the keyboard from the first tile to each.
fn three_kinds() -> Vec<PatternTile> {
    vec![
        PatternTile {
            built_in: true,
            ..tile("Ametrine", "Ametrine")
        },
        tile("Mine", "Mine"),
        PatternTile {
            unreadable: true,
            ..tile("Broken (unreadable)", "Broken")
        },
    ]
}

#[test]
fn a_built_in_preset_offers_no_delete() {
    on_ui_thread(|| {
        for (label, tabs, hint, cross, delete, space) in [
            (
                "Ametrine",
                3,
                "Replace the layers with the built-in preset Ametrine. Undo brings them back.",
                Some("preset_picked 0"),
                None,
                "preset_picked 0",
            ),
            (
                "Mine",
                4,
                "Replace the layers with your preset Mine. Undo brings them back. The cross or the Delete key deletes the preset.",
                Some("preset_delete Mine"),
                Some("preset_delete Mine"),
                "preset_picked 1",
            ),
            (
                "Broken (unreadable)",
                5,
                "This preset cannot be read by this version. Pick it to see what can be done.",
                Some("preset_delete Broken"),
                Some("preset_delete Broken"),
                "preset_delete Broken",
            ),
        ] {
            let (ui, _, _) = gallery(three_kinds());
            assert_eq!(
                button(&ui, label).accessible_description().as_deref(),
                Some(hint)
            );

            let (ui, calls, _) = gallery(three_kinds());
            click_tile(&ui, label, 14.0, 14.0);
            assert_eq!(calls.take(), [cross.unwrap_or_default()], "{label}: cross");

            let (ui, calls, _) = gallery(three_kinds());
            tab(&ui, tabs);
            keys(&ui, "Delete");
            let expected: Vec<String> = delete.into_iter().map(str::to_owned).collect();
            assert_eq!(calls.take(), expected, "{label}: Delete");

            let (ui, calls, _) = gallery(three_kinds());
            tab(&ui, tabs);
            keys(&ui, "Space");
            assert_eq!(calls.take(), [space], "{label}: Space");
        }

        // No delete is asked while a preset is written.
        let (ui, calls, _) = gallery(three_kinds());
        ui.global::<ColorPatternModel>().set_preset_busy(true);
        pump(0);
        click_tile(&ui, "Mine", 14.0, 14.0);
        assert_eq!(calls.take(), ["preset_picked 1"]);
        let (ui, calls, _) = gallery(three_kinds());
        ui.global::<ColorPatternModel>().set_preset_busy(true);
        pump(0);
        tab(&ui, 4);
        keys(&ui, "Delete");
        assert_eq!(calls.take(), [] as [String; 0]);
    });
}

/// Whether `inner` lies completely inside `outer`.
fn inside(inner: &ElementHandle, outer: &ElementHandle) -> bool {
    let (a, b) = (inner.absolute_position(), outer.absolute_position());
    let (small, big) = (inner.size(), outer.size());
    a.x >= b.x - 0.5
        && a.y >= b.y - 0.5
        && a.x + small.width <= b.x + big.width + 0.5
        && a.y + small.height <= b.y + big.height + 0.5
}

#[test]
fn the_delete_question_is_in_view_in_a_small_window() {
    on_ui_thread(|| {
        for chord in ["Space", "Return"] {
            let tiles = (1..=12)
                .map(|at| tile(&format!("P{at}"), &format!("P{at}")))
                .collect();
            let (ui, calls, list) = gallery(tiles);
            pleochroma_cut_ui_units::resize!(ui, 960.0, 640.0);
            pump(0);
            wheel(&find_id(&ui, "PatternGallery::card"), -2000.0);
            pump(500);
            ui.global::<ColorPatternModel>()
                .invoke_preset_delete("P12".into());
            pump(0);

            let foot = find_id(&ui, "PatternGallery::foot");
            assert!((foot.size().height - 48.0).abs() < 0.5);
            assert!((foot.absolute_position().y + foot.size().height - 628.0).abs() < 0.5);
            assert!(inside(&button(&ui, "Delete"), &foot));
            assert!(inside(&button(&ui, "Cancel"), &foot));
            assert!(holds_focus(&ui, "PatternGallery::question_close"));
            assert_eq!(calls.take(), ["preset_delete P12"]);
            keys(&ui, chord);
            assert_eq!(calls.take(), ["preset_delete_cancelled"], "{chord}");
            assert_eq!(list.row_count(), 12);
        }
    });
}

/// The height of the bar at the bottom of the card.
fn foot_height(ui: &PatternGalleryUnit) -> f32 {
    if exists_id(ui, "PatternGallery::foot") {
        find_id(ui, "PatternGallery::foot").size().height
    } else {
        0.0
    }
}

fn card_height(ui: &PatternGalleryUnit) -> f32 {
    find_id(ui, "PatternGallery::card").size().height
}

#[test]
fn the_bar_shows_the_question_the_refusal_or_the_name_field() {
    const REFUSAL: &str = "The preset 'Future' was saved by a newer Pleochroma. Use the newer Pleochroma to change it.";
    on_ui_thread(|| {
        let (ui, calls, _) = gallery(vec![tile("Mine", "Mine")]);
        let model = ui.global::<ColorPatternModel>();
        assert!(!exists(&ui, "Delete"));
        assert!(!exists(&ui, "Preset Name"));
        assert!(foot_height(&ui).abs() < 0.5);
        assert!((card_height(&ui) - 534.0).abs() < 0.5);

        model.set_preset_delete_prompt("Delete it?".into());
        model.set_preset_delete_allowed(true);
        pump(0);
        assert!(exists(&ui, "Delete"));
        assert!(exists(&ui, "Cancel"));
        assert!((foot_height(&ui) - 48.0).abs() < 0.5);
        assert!((card_height(&ui) - 582.0).abs() < 0.5);
        let scroll = find_id(&ui, "PatternGallery::scroll");
        let foot = find_id(&ui, "PatternGallery::foot");
        let end = scroll.absolute_position().y + scroll.size().height;
        assert!((end - foot.absolute_position().y).abs() < 0.5);

        model.set_preset_delete_prompt("".into());
        pump(200);
        model.set_preset_delete_prompt(REFUSAL.into());
        model.set_preset_delete_allowed(false);
        pump(0);
        assert!(exists(&ui, "Close"));
        assert!(!exists(&ui, "Delete"));
        assert!((foot_height(&ui) - 48.0).abs() < 0.5);
        calls.clear();
        keys(&ui, "Space");
        assert_eq!(calls.take(), ["preset_delete_cancelled"]);

        model.set_preset_naming(true);
        pump(0);
        assert!(!exists(&ui, "Delete"));
        assert!(exists(&ui, "Preset Name"));
        assert!(exists(&ui, "Save"));
        assert!(exists(&ui, "Cancel"));
        assert!(focus_path(&ui).iter().any(|name| name.contains("LineEdit")));
        assert!((foot_height(&ui) - 48.0).abs() < 0.5);
    });
}

#[test]
fn a_saved_preset_is_deleted_only_after_the_answer() {
    on_ui_thread(|| {
        let (ui, calls, _) = gallery(vec![tile("Mine", "Mine"), tile("Other", "Other")]);
        let question = "Delete the preset 'Mine'? It cannot be undone.";
        hover(&ui, "Mine");
        let cross = button(&ui, "Delete preset Mine");
        assert_eq!(
            cross.accessible_description().as_deref(),
            Some("Delete this preset. It asks first.")
        );
        click(&cross);
        assert_eq!(calls.take(), ["preset_delete Mine"]);
        assert!(exists(&ui, "Mine"));
        assert!(exists(&ui, question));
        assert!(ui.global::<ColorPatternModel>().get_gallery_open());

        keys(&ui, "Escape");
        assert_eq!(calls.take(), ["preset_delete_cancelled"]);
        assert!(ui.global::<ColorPatternModel>().get_gallery_open());
        pump(200);

        for _ in 0..12 {
            if element_holds_keyboard(&ui, &button(&ui, "Mine")) {
                break;
            }
            keys(&ui, "Tab");
        }
        keys(&ui, "Delete");
        assert_eq!(calls.take(), ["preset_delete Mine"]);

        let delete = button(&ui, "Delete");
        assert_eq!(
            delete.accessible_description().as_deref(),
            Some("Remove this preset for good.")
        );
        click(&delete);
        assert_eq!(calls.take(), ["preset_delete_confirmed"]);
        assert!(!exists(&ui, "Mine"));
    });
}
