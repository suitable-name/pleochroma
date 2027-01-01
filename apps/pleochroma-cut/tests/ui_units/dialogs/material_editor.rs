//! The Gem Material Editor: while a save or delete is on its way, the keyboard after a
//! question, its recipe undo keys and what Enter does.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ColorVariantsModel, KeyboardHolder, KeyboardModel,
    MaterialEditorDialogUnit, MaterialRulesModel, MaterialTemplateView, PhysicscolorModel,
    PreferencesModel, ViewportModel, Zoning, click, click_at, exists, find, focus_path,
    keyboard_is_held, keys, on_ui_thread, pump, type_text,
};
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};
use uiprobe::ElementRoot as _;

use crate::holder::answer_holder;

mod curve_undo;

/// The open editor, with Save allowed by the shared checks.
fn editor() -> MaterialEditorDialogUnit {
    let ui = MaterialEditorDialogUnit::new().expect("the unit is built");
    ui.global::<MaterialRulesModel>()
        .on_save_blocked(|_, _, _, _, _| "".into());
    let model = ui.global::<ViewportModel>();
    model.set_material_name_matches_source(true);
    model.set_material_editor_open(true);
    pump(50);
    ui
}

fn enabled(ui: &MaterialEditorDialogUnit, label: &str) -> Option<bool> {
    find(ui, AccessibleRole::Button, label).accessible_enabled()
}

/// The shared check's answer while the Color Pattern window is or is not open.
fn pattern_sentence(pattern: bool) -> SharedString {
    if pattern {
        "Close the Color Pattern window first."
    } else {
        ""
    }
    .into()
}

/// Pins: while a save runs the editor says so and nothing closes or repeats it.
fn nothing_happens_while_saving() {
    let ui = editor();
    let model = ui.global::<ViewportModel>();
    let saves = Calls::<()>::default();
    let sink = saves.sink();
    model.on_save_custom_material(move |_, _, _, _, _, _, _, _, _, _| sink(()));
    assert_eq!(enabled(&ui, "Save"), Some(true));
    click(&find(&ui, AccessibleRole::Button, "Save"));
    assert_eq!(saves.take().len(), 1);

    model.set_material_saving(true);
    pump(0);
    assert_eq!(enabled(&ui, "Saving..."), Some(false));
    assert_eq!(enabled(&ui, "Delete"), Some(false));
    click(&find(&ui, AccessibleRole::Button, "Saving..."));
    click(&find(&ui, AccessibleRole::Button, "Delete"));
    keys(&ui, "Escape");
    keys(&ui, "Return");
    click_at(&ui, 10.0, 10.0);
    assert_eq!(saves.take(), [] as [(); 0]);
    assert!(model.get_material_editor_open());

    // A refused save: the busy state ends and the number stays.
    model.set_material_saving(false);
    pump(0);
    assert!(model.get_material_editor_open());
    assert_eq!(enabled(&ui, "Save"), Some(true));
    click(&find(&ui, AccessibleRole::Button, "Save"));
    assert_eq!(saves.take().len(), 1);

    model.set_material_editor_done(1);
    pump(0);
    assert!(!model.get_material_editor_open());
}

/// Pins: a delete leaves the editor open until its answer raises the number.
fn a_delete_closes_on_the_answer() {
    let ui = editor();
    let model = ui.global::<ViewportModel>();
    let deletes = Calls::<()>::default();
    let sink = deletes.sink();
    model.on_delete_custom_material(move |_| sink(()));
    click(&find(&ui, AccessibleRole::Button, "Delete"));
    keys(&ui, "Return");
    assert_eq!(deletes.take().len(), 1);
    assert!(model.get_material_editor_open());
    model.set_material_editor_done(1);
    pump(0);
    assert!(!model.get_material_editor_open());
}

/// How a test row makes the dialog ask one of its questions.
enum Question {
    Discard,
    Delete,
    Overwrite,
}

#[test]
fn escape_works_again_after_a_question_was_cancelled() {
    on_ui_thread(|| {
        for (question, heading) in [
            (Question::Discard, "Discard Edits?"),
            (Question::Delete, "Delete Material?"),
            (Question::Overwrite, "Overwrite Material?"),
        ] {
            let ui = editor();
            answer_holder!(ui);
            let rules = ui.global::<MaterialRulesModel>();
            rules.set_discard_title("Discard Edits?".into());
            rules.set_delete_title("Delete Material?".into());
            rules.set_overwrite_title("Overwrite Material?".into());
            let model = ui.global::<ViewportModel>();
            match question {
                Question::Discard => {
                    click(&find(&ui, AccessibleRole::TextInput, "Material Name"));
                    type_text(&ui, "x");
                    keys(&ui, "Escape");
                }
                Question::Delete => click(&find(&ui, AccessibleRole::Button, "Delete")),
                Question::Overwrite => {
                    let weak = ui.as_weak();
                    model.on_overwrite_declined(move || {
                        let ui = weak.unwrap();
                        ui.global::<ViewportModel>()
                            .set_material_overwrite_asked(SharedString::default());
                    });
                    click(&find(&ui, AccessibleRole::Button, "Save"));
                    // The save job found the name taken and asks.
                    model.set_material_overwrite_asked("Mine".into());
                }
            }
            pump(50);
            assert!(exists(&ui, heading), "{heading} is asked");

            keys(&ui, "Escape");
            pump(150);
            assert!(!exists(&ui, heading), "{heading} is gone");
            assert!(model.get_material_editor_open(), "{heading}");

            keys(&ui, "Escape");
            pump(50);
            if matches!(question, Question::Discard) {
                assert!(exists(&ui, "Discard"), "{heading}: the question is asked again");
                assert!(model.get_material_editor_open());
            } else {
                assert!(!model.get_material_editor_open(), "{heading}: the clean dialog closes");
            }
            assert_eq!(ui.get_leaked(), 0, "{heading}");
        }
    });
}

/// Save follows the optics sentence, which hears the Simple mode and the index.
#[test]
fn the_index_message_blocks_save() {
    on_ui_thread(|| {
        for (index, allowed) in [(0.9_f32, false), (1.5, true)] {
            let ui = MaterialEditorDialogUnit::new().expect("the unit is built");
            let rules = ui.global::<MaterialRulesModel>();
            rules.on_save_blocked(|_, _, _, _, _| "".into());
            rules.on_optics_message(|simple, ri, _, _, _, _| {
                if simple && ri < 1.0 { "Low." } else { "" }.into()
            });
            let model = ui.global::<ViewportModel>();
            model.set_material_name_matches_source(true);
            model.set_material_editor_edit_name("Mine".into());
            model.set_selected_custom_material_valid(true);
            model.set_selected_custom_material_ri(index);
            model.set_material_editor_open(true);
            pump(50);
            assert_eq!(enabled(&ui, "Save"), Some(allowed), "{index}");
            let said = find(&ui, AccessibleRole::Button, "Save").accessible_description();
            assert_eq!(
                said.is_some_and(|text| text.contains("Low.")),
                !allowed,
                "{index}"
            );
        }
    });
}

/// The app's close guard reads the flag, which a new dialog writes afresh.
#[test]
fn the_material_editor_tells_the_model_when_it_holds_edits() {
    on_ui_thread(|| {
        let ui = editor();
        let model = ui.global::<ViewportModel>();
        pump(0);
        assert!(!model.get_material_editor_dirty());
        click(&find(&ui, AccessibleRole::TextInput, "Material Name"));
        keys(&ui, "End");
        type_text(&ui, "x");
        pump(0);
        assert!(model.get_material_editor_dirty());
        keys(&ui, "Backspace");
        pump(0);
        assert!(!model.get_material_editor_dirty());
        type_text(&ui, "x");
        pump(0);
        assert!(model.get_material_editor_dirty());
        model.set_material_editor_open(false);
        pump(0);
        model.set_material_editor_open(true);
        pump(0);
        assert!(!model.get_material_editor_dirty());
    });
}

#[test]
fn the_recipe_undo_belongs_to_the_physics_section() {
    on_ui_thread(|| {
        let ui = editor();
        answer_holder!(ui);
        let physics = ui.global::<PhysicscolorModel>();
        let undone = Calls::<()>::default();
        let sink = undone.sink();
        physics.on_undo(move || sink(()));
        let redone = Calls::<()>::default();
        let sink = redone.sink();
        physics.on_redo(move || sink(()));

        physics.set_show_physics_section(true);
        pump(50);
        for chord in ["Ctrl+Z", "Ctrl+Y", "Ctrl+Shift+Z", "Ctrl+K"] {
            keys(&ui, chord);
        }
        assert_eq!(undone.take().len(), 1);
        assert_eq!(redone.take().len(), 2);

        physics.set_show_physics_section(false);
        pump(50);
        keys(&ui, "Ctrl+Z");
        assert_eq!(undone.take(), [] as [(); 0]);
        assert_eq!(redone.take(), [] as [(); 0]);
        assert_eq!(ui.get_leaked(), 0);
    });
}

#[test]
fn enter_saves_the_material_from_a_field_and_does_not_apply_it() {
    on_ui_thread(|| {
        let ui = MaterialEditorDialogUnit::new().expect("the unit is built");
        ui.global::<MaterialRulesModel>()
            .on_save_blocked(|_, _, _, _, _| "".into());
        let model = ui.global::<ViewportModel>();
        model.set_material_name_matches_source(true);
        model.set_material_editor_edit_name("Mine".into());
        model.set_material_editor_open(true);
        pump(50);
        answer_holder!(ui);
        let saves = Calls::<(String, bool)>::default();
        let sink = saves.sink();
        model.on_save_custom_material(move |name, _, _, _, _, _, _, _, _, apply| {
            sink((name.to_string(), apply));
        });
        let enter = || {
            keys(&ui, "Return");
            pump(0);
        };

        // The dialog itself has the keyboard right after it opened.
        enter();
        assert_eq!(saves.take(), [("Mine".to_owned(), false)]);

        click(&find(&ui, AccessibleRole::TextInput, "Material Name"));
        type_text(&ui, "2");
        enter();
        assert_eq!(saves.take(), [("Mine2".to_owned(), false)]);

        model.set_material_name_is_blank(true);
        pump(0);
        enter();
        model.set_material_name_is_blank(false);
        model.set_material_saving(true);
        pump(0);
        enter();
        model.set_material_saving(false);
        let physics = ui.global::<PhysicscolorModel>();
        physics.set_solving(true);
        pump(0);
        enter();
        physics.set_solving(false);
        pump(0);
        assert_eq!(saves.take(), [] as [(String, bool); 0]);

        click(&find(&ui, AccessibleRole::Button, "Save & Apply"));
        assert_eq!(saves.take(), [("Mine2".to_owned(), true)]);
        assert!(model.get_material_editor_open());
    });
}

/// Another mix of end members writes the index and the gravity and leaves the typed curve; a
/// new host writes the whole form and goes back to the Simple curve.
#[test]
fn a_mix_proposal_leaves_the_typed_dispersion_and_the_curve_mode() {
    on_ui_thread(|| {
        let ui = MaterialEditorDialogUnit::new().expect("the unit is built");
        ui.global::<ViewportModel>().set_material_editor_open(true);
        pump(50);
        let physics = ui.global::<PhysicscolorModel>();
        physics.set_restored_values(ModelRc::new(VecModel::from(vec![
            1.5_f32, 0.25, 0.0, 3.5, 0.0,
        ])));
        physics.set_restored_choices(ModelRc::new(VecModel::from(vec![
            0, 0, 1, 0, 0, 0, 0, 0, 0,
        ])));
        physics.set_restored_coefficients(ModelRc::new(VecModel::from(vec![
            SharedString::from("1");
            30
        ])));
        physics.set_restore_serial(1);
        pump(50);

        physics.set_prefill_ri(1.75);
        physics.set_prefill_sg(4.25);
        physics.set_prefill_dispersion(0.5);
        physics.set_mix_serial(1);
        pump(50);
        let values = || physics.get_draft_values().iter().collect::<Vec<_>>();
        let curve_mode = || physics.get_draft_choices().row_data(2);
        assert_eq!(values(), [1.75, 0.25, 0.0, 4.25, 0.0]);
        assert_eq!(curve_mode(), Some(1));

        physics.set_prefill_serial(1);
        pump(50);
        assert_eq!(values().get(1), Some(&0.5));
        assert_eq!(curve_mode(), Some(0));
    });
}

#[test]
fn every_way_out_of_the_material_editor_says_that_it_closed() {
    on_ui_thread(|| {
        let ui = MaterialEditorDialogUnit::new().expect("the unit is built");
        ui.global::<MaterialRulesModel>()
            .on_save_blocked(|_, _, _, _, _| "".into());
        ui.global::<ViewportModel>()
            .set_material_name_matches_source(true);
        let physics = ui.global::<PhysicscolorModel>();
        let closed = Calls::<()>::default();
        let sink = closed.sink();
        physics.on_dialog_closed(move || sink(()));
        let model = ui.global::<ViewportModel>();
        let open = || {
            model.set_material_editor_open(true);
            pump(600);
        };

        open();
        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        assert_eq!(closed.take().len(), 1);
        assert!(!model.get_material_editor_open());

        open();
        physics.set_dirty(true);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Cancel"));
        assert_eq!(closed.take().len(), 0);
        assert!(exists(&ui, "Discard"));

        pump(600);
        click(&find(&ui, AccessibleRole::Button, "Discard"));
        assert_eq!(closed.take().len(), 1);
        assert!(!model.get_material_editor_open());

        physics.set_dirty(false);
        open();
        keys(&ui, "Escape");
        assert_eq!(closed.take().len(), 1);
        assert!(!model.get_material_editor_open());
    });
}

/// The Simple interface keeps the template, the name, the index and dispersion sliders and the
/// specific gravity as a typed field; the Advanced one adds the rest.
#[test]
fn the_simple_material_editor_shows_what_its_header_says() {
    on_ui_thread(|| {
        for simple in [true, false] {
            let ui = MaterialEditorDialogUnit::new().expect("the unit is built");
            // Tall enough that no section is scrolled out of sight.
            pleochroma_cut_ui_units::resize!(ui, 700.0, 4000.0);
            ui.global::<PreferencesModel>().set_simple_mode(simple);
            ui.global::<MaterialRulesModel>()
                .on_save_blocked(|_, _, _, _, _| "".into());
            ui.global::<MaterialRulesModel>()
                .on_birefringence_label(|_| "Birefringence (\u{394}n = ne \u{2212} no):".into());
            let model = ui.global::<ViewportModel>();
            model.set_material_name_matches_source(true);
            model.set_material_editor_edit_name("Mine".into());
            model.set_material_editor_open(true);
            pump(50);

            assert!(exists(&ui, "Preset Template"), "simple {simple}");
            for (role, label) in [
                (AccessibleRole::TextInput, "Material Name"),
                (AccessibleRole::Slider, "Refractive Index (nd):"),
                (AccessibleRole::Slider, "Dispersion (Fire \u{394}nF-C):"),
                (AccessibleRole::TextInput, "Specific Gravity"),
            ] {
                let _found = find(&ui, role, label);
            }
            let gravity_sliders = ui
                .root_element()
                .query_descendants()
                .match_accessible_role(AccessibleRole::Slider)
                .find_all()
                .iter()
                .filter_map(uiprobe::ElementHandle::accessible_label)
                .filter(|label| label.to_lowercase().contains("gravity"))
                .count();
            assert_eq!(gravity_sliders, 0, "simple {simple}");
            for label in [
                "Birefringence (\u{394}n = ne \u{2212} no):",
                "Crystal System",
                "Optical Character",
            ] {
                assert_eq!(exists(&ui, label), !simple, "simple {simple}: {label}");
            }
        }
    });
}

/// The editor opened as the Material Reference asks for it: on the named source "Sapphire"
/// under a new name, with `template` to load over it, while the stored values of another
/// material (index 1.62, gravity 4.0) are what was pushed. Returns the names the Color Variants
/// section was opened on.
fn opened_on_sapphire(template: &str, delta: f32) -> (MaterialEditorDialogUnit, Vec<String>) {
    let ui = MaterialEditorDialogUnit::new().expect("the unit is built");
    let rules = ui.global::<MaterialRulesModel>();
    rules.on_template_index(|name| if name == "Sapphire" { 6 } else { -1 });
    rules.on_template(move |_| MaterialTemplateView {
        found: true,
        name: "Custom Sapphire".into(),
        ri: 1.768,
        disp: 0.0106,
        biref: -0.008,
        color_idx: 1,
        crystal_system_idx: 3,
        optical_character_idx: 2,
        biaxial_delta: delta,
    });
    let opened = Calls::<String>::default();
    let sink = opened.sink();
    ui.global::<ColorVariantsModel>()
        .on_opened(move |name| sink(name.to_string()));
    let model = ui.global::<ViewportModel>();
    model.set_selected_custom_material_valid(true);
    model.set_selected_custom_material_ri(1.62);
    model.set_selected_custom_material_specific_gravity(4.0);
    model.set_material_editor_edit_name("Sapphire".into());
    model.set_material_editor_new_name("Custom Sapphire".into());
    model.set_material_editor_template(template.into());
    model.set_material_editor_open(true);
    pump(50);
    let names = opened.take();
    (ui, names)
}

/// The dialog fills itself from the named source first and loads the template after that, so
/// the specific gravity is the source's and the optics are the template's.
#[test]
fn a_template_is_loaded_over_the_values_of_its_source() {
    on_ui_thread(|| {
        let (ui, opened) = opened_on_sapphire("Sapphire", 0.0);
        let name = find(&ui, AccessibleRole::TextInput, "Material Name").accessible_value();
        assert_eq!(name.as_deref(), Some("Custom Sapphire"));
        assert_eq!(opened.last().map(String::as_str), Some("Sapphire"));
        let values = ui
            .global::<PhysicscolorModel>()
            .get_draft_values()
            .iter()
            .collect::<Vec<_>>();
        assert_eq!(values, [1.768, 0.0106, -0.008, 4.0, 0.0]);
        let model = ui.global::<ViewportModel>();
        assert_eq!(model.get_material_editor_edit_name(), "");
        assert_eq!(model.get_material_editor_new_name(), "");
        assert_eq!(model.get_material_editor_template(), "");

        // No template and a name that is no entry leave the stored values.
        for template in ["", "Nothing"] {
            let (ui, _) = opened_on_sapphire(template, 0.0);
            let values = ui.global::<PhysicscolorModel>().get_draft_values();
            assert_eq!(values.row_data(0), Some(1.62), "{template:?}");
        }
    });
}

/// What a press of a Save button handed over.
struct Saved {
    name: String,
    /// Index, dispersion, birefringence, biaxial delta and specific gravity.
    numbers: [f32; 5],
    /// Crystal system and optical character.
    choices: [i32; 2],
    apply: bool,
}

/// The Save buttons hand over the values on screen, each in its own place.
#[test]
fn save_hands_over_the_values_on_screen_in_their_order() {
    on_ui_thread(|| {
        for (button, apply) in [("Save", false), ("Save & Apply", true)] {
            let (ui, _) = opened_on_sapphire("Sapphire", 0.3);
            let saves = Calls::<Saved>::default();
            let sink = saves.sink();
            ui.global::<ViewportModel>().on_save_custom_material(
                move |name, ri, disp, biref, _, system, character, delta, gravity, apply| {
                    sink(Saved {
                        name: name.to_string(),
                        numbers: [ri, disp, biref, delta, gravity],
                        choices: [system, character],
                        apply,
                    });
                },
            );
            click(&find(&ui, AccessibleRole::Button, button));

            let calls = saves.take();
            assert_eq!(calls.len(), 1, "{button}");
            let stored = &calls[0];
            assert_eq!(stored.name, "Custom Sapphire", "{button}");
            assert_eq!(stored.choices, [3, 2], "{button}");
            assert_eq!(stored.apply, apply, "{button}");
            for (read, wanted) in stored.numbers.iter().zip([1.768, 0.0106, -0.008, 0.3, 4.0]) {
                assert!((read - wanted).abs() < 1e-6, "{button}: {read} for {wanted}");
            }
        }
    });
}

/// A start with a new name counts as edited; an edit of a saved material does not.
#[test]
fn a_fresh_duplicate_asks_before_it_closes() {
    on_ui_thread(|| {
        let ui = MaterialEditorDialogUnit::new().expect("the unit is built");
        let rules = ui.global::<MaterialRulesModel>();
        rules.on_save_blocked(|_, _, _, _, _| "".into());
        rules.set_discard_title("Discard Changes?".into());
        let model = ui.global::<ViewportModel>();
        for (edit_name, new_name, as_copy, shown, asks) in [
            ("Sapphire", "Custom Sapphire", false, "Custom Sapphire", true),
            ("My Tourmaline", "My Tourmaline Copy", true, "My Tourmaline Copy", true),
            ("My Tourmaline", "", true, "My Tourmaline Copy", true),
            ("My Tourmaline", "", false, "My Tourmaline", false),
        ] {
            let row = format!("{edit_name:?} {new_name:?} {as_copy}");
            model.set_selected_custom_material_valid(true);
            model.set_selected_custom_material_ri(1.62);
            model.set_material_editor_edit_name(edit_name.into());
            model.set_material_editor_new_name(new_name.into());
            model.set_material_editor_as_copy(as_copy);
            model.set_material_editor_open(true);
            pump(600);
            let name = find(&ui, AccessibleRole::TextInput, "Material Name").accessible_value();
            assert_eq!(name.as_deref(), Some(shown), "{row}");
            click(&find(&ui, AccessibleRole::Button, "Cancel"));
            pump(50);
            assert_eq!(exists(&ui, "Discard"), asks, "{row}");
            assert_eq!(model.get_material_editor_open(), asks, "{row}");
            model.set_material_editor_open(false);
            pump(50);
        }
    });
}

/// The warning row, the reason of Save and its enabling come from one sentence.
#[test]
fn the_dialog_repeats_the_sentence_and_turns_save_off() {
    on_ui_thread(|| {
        const BLANK: &str = "Give the material a name first.";
        let ui = editor();
        let model = ui.global::<ViewportModel>();
        let said = |ui: &MaterialEditorDialogUnit, sentence: &str| {
            find(ui, AccessibleRole::Button, "Save")
                .accessible_description()
                .is_some_and(|text| text.contains(sentence))
        };

        model.set_material_name_problem("Nope.".into());
        pump(50);
        assert!(exists(&ui, "Nope."));
        assert_eq!(enabled(&ui, "Save"), Some(false));
        assert!(said(&ui, "Nope."));

        model.set_material_name_problem(SharedString::default());
        pump(50);
        assert!(!exists(&ui, "Nope."));
        assert_eq!(enabled(&ui, "Save"), Some(true));

        ui.global::<MaterialRulesModel>()
            .on_save_blocked(|_, _, _, _, _| BLANK.into());
        model.set_material_name_is_blank(true);
        pump(50);
        assert_eq!(enabled(&ui, "Save"), Some(false));
        assert!(said(&ui, BLANK));
    });
}

/// Delete follows the reason Rust gives; the open Color Pattern window comes first. A draft
/// error stops Save and not Delete.
#[test]
fn the_delete_button_shows_the_reason_rust_gives() {
    on_ui_thread(|| {
        const DRAFT: &str =
            "The stored inclusion families of 'Mine' cannot be edited by this version.";
        const NOT_SAVED: &str = "This material is not saved yet.";
        const HINT: &str =
            "Delete this custom material for good. You are asked to confirm first.";
        for (blocked, pattern_open, draft_error, sentence) in [
            ("", false, DRAFT, HINT),
            (NOT_SAVED, false, "", NOT_SAVED),
            (NOT_SAVED, true, "", "Close the Color Pattern window first."),
        ] {
            let ui = editor();
            ui.global::<MaterialRulesModel>()
                .on_save_blocked(|_, pattern, _, _, _| pattern_sentence(pattern));
            let model = ui.global::<ViewportModel>();
            model.set_material_delete_blocked(blocked.into());
            model.set_material_draft_error(draft_error.into());
            ui.global::<Zoning>().set_pattern_editor_open(pattern_open);
            pump(50);
            let button = find(&ui, AccessibleRole::Button, "Delete");
            assert_eq!(button.accessible_enabled(), Some(sentence == HINT), "{sentence}");
            let said = button.accessible_description();
            assert!(
                said.as_deref().is_some_and(|text| text.contains(sentence)),
                "{said:?}"
            );
            if draft_error.is_empty() {
                continue;
            }
            assert_eq!(enabled(&ui, "Save"), Some(false), "{draft_error}");
            let deletes = Calls::<String>::default();
            let sink = deletes.sink();
            model.on_delete_custom_material(move |name| sink(name.to_string()));
            click(&button);
            pump(600);
            keys(&ui, "Return");
            assert_eq!(deletes.take().len(), 1);
        }
    });
}

/// The "relative to stone" check box is a change while it is drawn and differs from the
/// stored setting.
#[test]
fn a_ticked_zone_setting_asks_before_it_is_dropped() {
    on_ui_thread(|| {
        const TICK: &str = "Zone Geometry Relative to Stone Size";
        // Whether the box is drawn, how often it is clicked, and whether Cancel asks.
        for (drawn, clicks, asks) in [(true, 1, true), (true, 2, false), (false, 0, false)] {
            let ui = MaterialEditorDialogUnit::new().expect("the unit is built");
            ui.global::<MaterialRulesModel>()
                .on_save_blocked(|_, _, _, _, _| "".into());
            let model = ui.global::<ViewportModel>();
            model.set_material_name_matches_source(true);
            model.set_material_editor_edit_name("Layered".into());
            model.set_selected_custom_material_valid(true);
            let zoning = ui.global::<Zoning>();
            zoning.set_pattern_state(1);
            zoning.set_show_relative_to_stone(drawn);
            // The section lies below the fold of the dialog's `ScrollView`.
            pleochroma_cut_ui_units::resize!(ui, 700.0, 3000.0);
            model.set_material_editor_open(true);
            pump(600);
            for _ in 0..clicks {
                click(&find(&ui, AccessibleRole::Checkbox, TICK));
                pump(600);
            }
            if !drawn {
                zoning.set_material_relative_to_stone(true);
                pump(0);
            }

            click(&find(&ui, AccessibleRole::Button, "Cancel"));
            pump(50);
            assert_eq!(exists(&ui, "Discard"), asks, "{drawn} {clicks}");
            assert_eq!(model.get_material_editor_open(), asks, "{drawn} {clicks}");
        }
    });
}

/// The open pattern window and the running save are one reason each on the X, Cancel and
/// Delete, and nothing closes the editor while one holds it.
#[test]
fn the_material_editor_names_what_holds_it() {
    on_ui_thread(|| {
        const PATTERN: &str = "Close the Color Pattern window first.";
        const SAVING: &str = "The material is being saved. The dialog closes when that is done.";
        const UNSAVED: &str = "This material is not saved yet.";
        const BUTTONS: [(&str, &str); 3] = [
            (
                "Close the material editor. It asks first if there are unsaved edits.",
                "Close the material editor. It asks first if there are unsaved edits.",
            ),
            (
                "Cancel",
                "Close the editor. It asks first if there are unsaved edits.",
            ),
            (
                "Delete",
                "Delete this custom material for good. You are asked to confirm first.",
            ),
        ];
        // Pattern window open, save running, why Delete is blocked, and the reason shared by
        // the three buttons.
        for (pattern, saving, blocked, held) in [
            (true, false, "", Some(PATTERN)),
            (false, true, "", Some(SAVING)),
            (true, true, "", Some(PATTERN)),
            (false, false, "", None),
            (false, false, UNSAVED, None),
        ] {
            let row = format!("{pattern} {saving} {blocked:?}");
            let ui = editor();
            answer_holder!(ui);
            ui.global::<MaterialRulesModel>()
                .on_save_blocked(|_, pattern, _, _, _| pattern_sentence(pattern));
            let model = ui.global::<ViewportModel>();
            model.set_material_delete_blocked(blocked.into());
            model.set_material_saving(saving);
            ui.global::<Zoning>().set_pattern_editor_open(pattern);
            pump(50);

            for (label, hint) in BUTTONS {
                let own = (label == "Delete" && !blocked.is_empty()).then_some(blocked);
                let reason = held.or(own);
                let button = find(&ui, AccessibleRole::Button, label);
                assert_eq!(button.accessible_enabled(), Some(reason.is_none()), "{row}");
                let said = button.accessible_description();
                assert_eq!(said.as_deref(), Some(reason.unwrap_or(hint)), "{row}");
            }
            if saving {
                assert!(exists(&ui, "Saving..."), "{row}");
            }
            keys(&ui, "Escape");
            pump(50);
            assert_eq!(model.get_material_editor_open(), held.is_some(), "{row}");
        }
    });
}

#[test]
fn the_material_editor_waits_for_the_answer() {
    on_ui_thread(|| {
        nothing_happens_while_saving();
        a_delete_closes_on_the_answer();
    });
}
