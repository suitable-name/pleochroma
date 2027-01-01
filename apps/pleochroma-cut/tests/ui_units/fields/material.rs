//! The Material Editor's sections: the sentences Rust gives for the Gem Data fields, the specific
//! gravity's text, the Play-of-Color controls and the unsaved state of the inclusion families.

mod coefficients;
mod width;
pub use coefficients::{answer_axis, answer_dispersion};

use crate::support::pick;
use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, ElementHandle, FamilyRow, GemDataSectionUnit, InclusionFamiliesModel,
    InclusionFamiliesUnit, MaterialRulesModel, OpticsSlidersUnit, PreferencesModel,
    StructureParamsModel, StructureParamsUnit, StructureRanges, ViewportModel, click, click_at,
    element_holds_keyboard, exists, find, focus_path, holds_focus, keys, on_ui_thread, pump,
    type_text,
};
use pleochroma_editor::{
    material_editor::{birefringence_hint, birefringence_label},
    structure_card::{
        COLOR_RANGE_NM, COLOR_RANGE_STEP_NM, COVERAGE_RANGE, PURITY_RANGE, SIZE_RANGE,
    },
};
use pleochroma_ui_kit::rows::push_rows;
use slint::{ComponentHandle, Model, ModelExt, ModelRc, SharedString, VecModel};

/// The section with stand-in rules: "bad" is refused in the Mohs and care fields, "40" as a
/// specific gravity, and only "3,53" stands for a number.
fn section() -> GemDataSectionUnit {
    let ui = GemDataSectionUnit::new().expect("the unit is built");
    let rules = ui.global::<MaterialRulesModel>();
    rules.on_mohs_problem(|text| if text == "bad" { "M." } else { "" }.into());
    rules.on_care_problem(|text| if text == "bad" { "C." } else { "" }.into());
    rules.on_gravity_problem(|text| if text == "40" { "G." } else { "" }.into());
    rules.on_gravity_value(|text| if text == "3,53" { 3.53 } else { 0.0 });
    ui
}

#[test]
fn the_gem_rows_show_rusts_sentences() {
    on_ui_thread(|| {
        for (from, to, gravity, care, expected) in [
            ("", "", 0.0_f32, "", ""),
            ("7", "bad", 0.0, "", "M."),
            ("", "", 40.0, "", "G."),
            ("", "", 0.0, "bad", "C."),
            ("bad", "", 40.0, "bad", "M."),
        ] {
            let ui = section();
            let model = ui.global::<ViewportModel>();
            model.set_gem_data_mohs_from(from.into());
            model.set_gem_data_mohs_to(to.into());
            model.set_gem_data_care(care.into());
            ui.set_sg_val(gravity);
            pump(0);
            assert_eq!(ui.get_save_ok(), expected.is_empty(), "{expected}");
            assert_eq!(ui.get_blocked().as_str(), expected);
            let shown = [
                ("M.", from == "bad" || to == "bad"),
                ("G.", gravity > 30.0),
                ("C.", care == "bad"),
            ];
            for (sentence, at_row) in shown {
                assert_eq!(exists(&ui, sentence), at_row, "{sentence} with {expected}");
            }
        }
    });
}

#[test]
fn the_mohs_fields_describe_a_single_value_and_the_optional_range_end() {
    on_ui_thread(|| {
        let ui = section();
        for (label, description) in [
            (
                "Mohs Hardness From",
                "Enter a single hardness or the lower value of a range.",
            ),
            (
                "Mohs Hardness To",
                "Enter the upper value of a hardness range. Leave this blank for a single hardness.",
            ),
        ] {
            let field = find(&ui, AccessibleRole::TextInput, label);
            assert_eq!(field.accessible_description().as_deref(), Some(description));
        }
    });
}

#[test]
fn the_gravity_field_takes_a_comma() {
    on_ui_thread(|| {
        let ui = section();
        let field = |ui: &GemDataSectionUnit| -> ElementHandle {
            find(ui, AccessibleRole::TextInput, "Specific Gravity")
        };
        let shown =
            |ui: &GemDataSectionUnit| field(ui).accessible_value().map_or_default(String::from);
        let typed = |ui: &GemDataSectionUnit, text: &str| {
            keys(ui, "Ctrl+A");
            if text.is_empty() {
                keys(ui, "Backspace");
            } else {
                type_text(ui, text);
            }
            pump(0);
        };
        click(&field(&ui));

        typed(&ui, "3,53");
        assert_eq!(shown(&ui), "3,53");
        assert_eq!(ui.get_sg_val().to_bits(), 3.53_f32.to_bits());
        assert!(ui.get_save_ok());

        typed(&ui, "40");
        assert_eq!(shown(&ui), "40");
        assert_eq!(ui.get_sg_val().to_bits(), 0.0_f32.to_bits());
        assert!(!ui.get_save_ok());
        assert!(exists(&ui, "G."));

        typed(&ui, "");
        assert_eq!(shown(&ui), "");
        assert_eq!(ui.get_sg_val().to_bits(), 0.0_f32.to_bits());
        assert!(ui.get_save_ok());

        ui.set_sg_val(3.5234);
        pump(0);
        assert_eq!(shown(&ui), "3.52");
        assert_eq!(ui.get_sg_val().to_bits(), 3.5234_f32.to_bits());
        click(&field(&ui));
        pump(600);
        click_at(&ui, 430.0, 590.0);
        pump(0);
        assert_eq!(shown(&ui), "3.52");
        assert_eq!(ui.get_sg_val().to_bits(), 3.5234_f32.to_bits());
    });
}

const UNAPPLIED_NOTE: &str = "This structure names no kind, so it is saved but not rendered. \
                              Pick Opal or Labradorite to render it.";

/// The Play-of-Color section in the Advanced interface, with the three pattern names.
fn structure_unit() -> StructureParamsUnit {
    let ui = StructureParamsUnit::new().expect("the unit is built");
    ui.global::<PreferencesModel>().set_simple_mode(false);
    let labels = ["Pinfire", "Harlequin", "Broad Flash"].map(SharedString::from);
    ui.global::<StructureParamsModel>()
        .set_pattern_labels(ModelRc::new(VecModel::from(labels.to_vec())));
    structure_ranges(&ui);
    ui
}

/// Gives the section the ranges of the shared card, as the app does.
fn structure_ranges(ui: &StructureParamsUnit) {
    ui.global::<StructureParamsModel>()
        .set_ranges(StructureRanges {
            size_min: SIZE_RANGE.0,
            size_max: SIZE_RANGE.1,
            color_min: COLOR_RANGE_NM.0,
            color_max: COLOR_RANGE_NM.1,
            color_step: COLOR_RANGE_STEP_NM,
            purity_min: PURITY_RANGE.0,
            purity_max: PURITY_RANGE.1,
            coverage_min: COVERAGE_RANGE.0,
            coverage_max: COVERAGE_RANGE.1,
        });
}

#[test]
fn a_stored_low_coverage_can_be_set_again() {
    on_ui_thread(|| {
        let ui = structure_unit();
        let model = ui.global::<StructureParamsModel>();
        model.set_enabled(true);
        model.set_use_size(true);
        model.set_coverage(0.02);
        pump(0);
        let slider = |label: &str| find(&ui, AccessibleRole::Slider, label);
        for (label, low, high) in [
            ("Play-of-Color Size", 0.01_f32, 5.0_f32),
            ("Play-of-Color Shortest Wavelength", 350.0, 900.0),
            ("Play-of-Color Longest Wavelength", 350.0, 900.0),
            ("Play-of-Color Purity", 0.01, 0.3),
            ("Play-of-Color Coverage", 0.0, 1.0),
        ] {
            assert_eq!(
                slider(label).accessible_value_minimum(),
                Some(low),
                "{label}"
            );
            assert_eq!(
                slider(label).accessible_value_maximum(),
                Some(high),
                "{label}"
            );
        }
        for label in [
            "Play-of-Color Shortest Wavelength",
            "Play-of-Color Longest Wavelength",
        ] {
            assert_eq!(slider(label).accessible_value_step(), Some(5.0), "{label}");
        }

        let coverage = || slider("Play-of-Color Coverage");
        coverage().invoke_accessible_increment_action();
        pump(0);
        assert!((model.get_coverage() - 0.03).abs() < 1e-6);
        coverage().invoke_accessible_decrement_action();
        pump(0);
        assert!((model.get_coverage() - 0.02).abs() < 1e-6);
        coverage().set_accessible_value("0");
        pump(0);
        assert!(model.get_coverage().abs() < 1e-6);
    });
}

fn tick(ui: &StructureParamsUnit, label: &str) {
    click(&find(ui, AccessibleRole::Checkbox, label));
}

fn reset_button(ui: &StructureParamsUnit) -> ElementHandle {
    find(ui, AccessibleRole::Button, "Reset To Defaults")
}

fn list_reads(ui: &StructureParamsUnit, label: &str) -> Option<SharedString> {
    find(ui, AccessibleRole::Combobox, label).accessible_value()
}

/// Uses all four standard controls of the section: ticks it, picks the pattern one up and the
/// kind one down, and ticks Custom Size.
fn use_every_control(ui: &StructureParamsUnit) {
    let model = ui.global::<StructureParamsModel>();
    tick(ui, "Play-of-Color");
    assert!(model.get_enabled());
    pick(ui, "Play-of-Color Pattern", -1);
    pick(ui, "Play-of-Color Imitates", 1);
    tick(ui, "Custom Size");
    assert_eq!(model.get_pattern(), 0);
    assert_eq!(model.get_kind(), 1);
    assert!(model.get_use_size());
    assert!(exists(ui, "Play-of-Color Size"));
}

#[test]
fn reset_to_defaults_shows_what_it_set() {
    on_ui_thread(|| {
        let ui = structure_unit();
        let weak = ui.as_weak();
        ui.global::<StructureParamsModel>()
            .on_load_defaults(move |_| {
                let Some(ui) = weak.upgrade() else { return };
                let model = ui.global::<StructureParamsModel>();
                model.set_enabled(true);
                model.set_pattern(1);
                model.set_use_size(false);
            });
        use_every_control(&ui);

        click(&reset_button(&ui));
        pump(0);
        assert_eq!(
            list_reads(&ui, "Play-of-Color Pattern").as_deref(),
            Some("Harlequin")
        );
        assert_eq!(
            find(&ui, AccessibleRole::Checkbox, "Custom Size").accessible_checked(),
            Some(false)
        );
        assert!(!exists(&ui, "Play-of-Color Size"));
        assert_eq!(
            list_reads(&ui, "Play-of-Color Imitates").as_deref(),
            Some("Labradorite")
        );
    });
}

#[test]
fn the_structure_controls_follow_every_write_of_the_model() {
    on_ui_thread(|| {
        let ui = structure_unit();
        use_every_control(&ui);
        let model = ui.global::<StructureParamsModel>();

        model.set_kind(2);
        model.set_pattern(2);
        model.set_use_size(true);
        model.set_enabled(true);
        pump(0);
        assert_eq!(
            list_reads(&ui, "Play-of-Color Imitates").as_deref(),
            Some("Stored, Not Rendered")
        );
        assert_eq!(
            list_reads(&ui, "Play-of-Color Pattern").as_deref(),
            Some("Broad Flash")
        );
        assert_eq!(
            find(&ui, AccessibleRole::Checkbox, "Custom Size").accessible_checked(),
            Some(true)
        );
        assert!(exists(&ui, UNAPPLIED_NOTE));

        pick(&ui, "Play-of-Color Imitates", -1);
        assert_eq!(model.get_kind(), 1);
        assert_eq!(
            list_reads(&ui, "Play-of-Color Imitates").as_deref(),
            Some("Labradorite")
        );
        assert!(!exists(&ui, UNAPPLIED_NOTE));

        model.set_enabled(false);
        pump(0);
        assert_eq!(
            find(&ui, AccessibleRole::Checkbox, "Play-of-Color").accessible_checked(),
            Some(false)
        );
        assert!(!exists(&ui, "Play-of-Color Pattern"));
    });
}

/// Every value of the section, the floats as their bits.
fn structure_values(model: &StructureParamsModel<'_>) -> (bool, i32, i32, bool, [u32; 5], i32) {
    let floats = [
        model.get_size(),
        model.get_color_low(),
        model.get_color_high(),
        model.get_purity(),
        model.get_coverage(),
    ];
    (
        model.get_enabled(),
        model.get_kind(),
        model.get_pattern(),
        model.get_use_size(),
        floats.map(f32::to_bits),
        model.get_seed(),
    )
}

#[test]
fn ticking_play_of_color_again_brings_the_values_back() {
    on_ui_thread(|| {
        for kind in [1, 2] {
            let ui = structure_unit();
            ui.set_mounted(false);
            pump(0);
            let model = ui.global::<StructureParamsModel>();
            model.set_enabled(true);
            model.set_kind(kind);
            model.set_pattern(2);
            model.set_use_size(true);
            model.set_size(0.35);
            model.set_color_low(450.0);
            model.set_color_high(650.0);
            model.set_purity(0.08);
            model.set_coverage(0.5);
            model.set_seed(777);
            let resets = Calls::default();
            model.on_load_defaults(resets.sink());
            ui.set_mounted(true);
            pump(0);
            let stored = structure_values(&model);

            tick(&ui, "Play-of-Color");
            pump(600);
            assert!(!model.get_enabled(), "kind {kind}");
            assert!(exists(&ui, "edited"), "kind {kind}");

            tick(&ui, "Play-of-Color");
            pump(600);
            assert_eq!(structure_values(&model), stored, "kind {kind}");
            assert!(exists(&ui, "unchanged"), "kind {kind}");
            assert_eq!(resets.take(), [] as [i32; 0], "kind {kind}");
        }
    });
}

#[test]
fn only_the_reset_button_loads_the_defaults() {
    on_ui_thread(|| {
        let ui = structure_unit();
        let model = ui.global::<StructureParamsModel>();
        let resets = Calls::default();
        model.on_load_defaults(resets.sink());
        model.set_enabled(true);
        for (kind, asked) in [(1, Some(1)), (0, Some(0)), (2, None)] {
            model.set_kind(kind);
            pump(0);
            assert_eq!(
                reset_button(&ui).accessible_enabled(),
                Some(asked.is_some()),
                "kind {kind}"
            );
            click(&reset_button(&ui));
            assert_eq!(resets.take(), Vec::from_iter(asked), "kind {kind}");
        }
    });
}

fn tracked_families(rows: &ModelRc<FamilyRow>) -> Vec<FamilyRow> {
    rows.model_tracker().track_row_count_changes();
    (0..rows.row_count())
        .filter_map(|row| rows.row_data_tracked(row))
        .collect()
}

/// The family section with one needle family, and stand-ins for the three callbacks it uses:
/// the density is field 5, the note is "tilted" while the direction is Tilted.
fn families_unit() -> InclusionFamiliesUnit {
    let ui = InclusionFamiliesUnit::new().expect("the unit is built");
    let model = ui.global::<InclusionFamiliesModel>();
    model.set_rows(ModelRc::new(VecModel::from(vec![FamilyRow {
        kind: 0,
        dir: 0,
        turn: 60.0,
        tilt: 30.0,
        strength: 0.2,
        color: 1,
        cone: 0.1,
        forward: 0.3,
    }])));
    let weak = ui.as_weak();
    model.on_edit_family(move |index, field, value| {
        let Some(ui) = weak.upgrade() else { return };
        let rows = ui.global::<InclusionFamiliesModel>().get_rows();
        let Ok(index) = usize::try_from(index) else {
            return;
        };
        if let Some(mut row) = rows.row_data(index) {
            if field == 5 {
                row.strength = value;
            }
            rows.set_row_data(index, row);
        }
    });
    model.on_signature(|rows| {
        tracked_families(&rows)
            .iter()
            .map(|row| format!("{:.2}|{}", row.strength, row.dir))
            .collect::<Vec<_>>()
            .join(";")
            .into()
    });
    model.on_notes(|rows, _| {
        let tilted = tracked_families(&rows).iter().any(|row| row.dir == 3);
        if tilted { "tilted" } else { "" }.into()
    });
    ui
}

#[test]
fn each_step_of_the_dispersion_slider_shows() {
    on_ui_thread(|| {
        let ui = OpticsSlidersUnit::new().expect("the unit is built");
        ui.global::<PreferencesModel>().set_simple_mode(true);
        ui.set_disp_val(0.0256);
        pump(0);
        assert!(exists(&ui, "0.0256"));
        let slider = || {
            find(
                &ui,
                AccessibleRole::Slider,
                "Dispersion (Fire \u{394}nF-C):",
            )
        };
        let shown = || {
            let rounded = (f64::from(ui.get_disp_val()) * 10000.0).round() / 10000.0;
            format!("{rounded}")
        };

        let mut texts = vec!["0.0256".to_owned()];
        for _ in 0..2 {
            slider().invoke_accessible_increment_action();
            pump(0);
            let text = shown();
            assert!(exists(&ui, &text), "{text}");
            assert!(!texts.contains(&text), "{text}");
            texts.push(text);
        }
        slider().invoke_accessible_decrement_action();
        pump(0);
        assert_eq!(shown(), texts[1]);
        assert!(exists(&ui, &texts[1]));

        for (value, text) in [(0.0106_f32, "0.0106"), (0.0, "0"), (0.21, "0.21")] {
            ui.set_disp_val(value);
            pump(0);
            assert!(exists(&ui, text), "{text}");
        }
    });
}

#[test]
fn the_birefringence_slider_reads_as_the_character_says() {
    on_ui_thread(|| {
        let ui = OpticsSlidersUnit::new().expect("the unit is built");
        let rules = ui.global::<MaterialRulesModel>();
        rules.on_birefringence_label(|index| birefringence_label(index).into());
        rules.on_birefringence_hint(|index| birefringence_hint(index).into());
        ui.global::<PreferencesModel>().set_simple_mode(false);
        for (character, other) in [(1, 3), (3, 1), (1, 3)] {
            ui.set_character_idx(character);
            pump(0);
            let label = birefringence_label(character);
            let _slider = find(&ui, AccessibleRole::Slider, label);
            assert!(!exists(&ui, birefringence_label(other)), "{character}");
        }
        ui.global::<PreferencesModel>().set_simple_mode(true);
        pump(0);
        assert!(!exists(&ui, birefringence_label(1)));
    });
}

#[test]
fn each_step_of_the_purity_slider_shows() {
    on_ui_thread(|| {
        let ui = structure_unit();
        let model = ui.global::<StructureParamsModel>();
        model.set_enabled(true);
        model.set_purity(0.05);
        pump(0);
        assert!(exists(&ui, "5 %"));
        for text in ["5.5 %", "6 %"] {
            find(&ui, AccessibleRole::Slider, "Play-of-Color Purity")
                .invoke_accessible_increment_action();
            pump(0);
            assert!(exists(&ui, text), "{text}");
        }
        model.set_purity(0.3);
        pump(0);
        assert!(exists(&ui, "30 %"));
    });
}

/// The family section listing needles that show every field, then plates.
fn two_families() -> InclusionFamiliesUnit {
    let ui = families_unit();
    let model = ui.global::<InclusionFamiliesModel>();
    let mut needles = model.get_rows().row_data(0).expect("one row");
    needles.dir = 3;
    let mut plates = needles.clone();
    plates.kind = 1;
    plates.dir = 1;
    model.set_rows(ModelRc::new(VecModel::from(vec![needles, plates])));
    model.set_max_families(4);
    ui
}

/// How many controls of `role` are called `label`.
fn controls(ui: &InclusionFamiliesUnit, role: AccessibleRole, label: &str) -> usize {
    ElementHandle::find_by_accessible_label(ui, label)
        .filter(|element| element.accessible_role() == Some(role))
        .count()
}

#[test]
fn each_inclusion_family_has_names_of_its_own() {
    use AccessibleRole::{Button, Combobox, Slider, Spinbox};
    on_ui_thread(|| {
        let ui = two_families();
        let model = ui.global::<InclusionFamiliesModel>();
        let edits = Calls::<(i32, i32)>::default();
        let sink = edits.sink();
        model.on_edit_family(move |index, field, _| sink((index, field)));
        let removed = Calls::<i32>::default();
        model.on_remove_family(removed.sink());
        ui.set_mounted(true);
        pump(0);

        for (role, label) in [
            (Combobox, "Family 1 Kind"),
            (Combobox, "Family 1 Direction"),
            (Spinbox, "Family 1 Turn in Degrees"),
            (Spinbox, "Family 1 Tilt in Degrees"),
            (Slider, "Family 1 Density"),
            (Combobox, "Family 1 Color"),
            (Slider, "Family 1 Cone Width"),
            (Slider, "Family 1 Forwardness"),
            (Button, "Remove Family 1"),
            (Combobox, "Family 2 Kind"),
            (Combobox, "Family 2 Direction"),
            (Spinbox, "Family 2 Turn in Degrees"),
            (Slider, "Family 2 Density"),
            (Combobox, "Family 2 Color"),
            (Slider, "Family 2 Gloss Width"),
            (Button, "Remove Family 2"),
        ] {
            assert_eq!(controls(&ui, role, label), 1, "{label}");
        }
        for absent in [
            "Family 2 Cone Width",
            "Family 2 Tilt in Degrees",
            "Family 2 Forwardness",
            "Inclusion Family Kind",
            "Remove",
        ] {
            assert_eq!(
                ElementHandle::find_by_accessible_label(&ui, absent)
                    .filter(|element| element.accessible_role() != Some(AccessibleRole::Text))
                    .count(),
                0,
                "{absent}"
            );
        }

        find(&ui, Slider, "Family 2 Density").invoke_accessible_increment_action();
        pump(0);
        click(&find(&ui, Button, "Remove Family 1"));
        assert_eq!(edits.take(), [(1, 5)]);
        assert_eq!(removed.take(), [0]);
    });
}

#[test]
fn the_names_follow_a_removed_family() {
    on_ui_thread(|| {
        let ui = two_families();
        ui.set_mounted(true);
        pump(0);
        let rows = ui.global::<InclusionFamiliesModel>().get_rows();
        let list = rows
            .as_any()
            .downcast_ref::<VecModel<FamilyRow>>()
            .expect("the rows are a list");

        list.remove(0);
        pump(0);
        let _moved = find(&ui, AccessibleRole::Slider, "Family 1 Gloss Width");
        assert!(!exists(&ui, "Family 2 Gloss Width"));

        let mut row = rows.row_data(0).expect("one row");
        row.kind = 2;
        rows.set_row_data(0, row);
        pump(0);
        for label in ["Family 1 Cone Width", "Family 1 Forwardness"] {
            let _slider = find(&ui, AccessibleRole::Slider, label);
        }
        assert!(!exists(&ui, "Family 1 Direction"));
    });
}

#[test]
fn removing_a_family_keeps_the_keyboard_in_the_section() {
    on_ui_thread(|| {
        let ui = families_unit();
        let model = ui.global::<InclusionFamiliesModel>();
        let first = model.get_rows().row_data(0).expect("one row");
        model.set_rows(ModelRc::new(VecModel::from(vec![first.clone(), first])));
        model.set_max_families(4);
        let weak = ui.as_weak();
        model.on_remove_family(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let families = ui.global::<InclusionFamiliesModel>();
            let mut rows: Vec<FamilyRow> = families.get_rows().iter().collect();
            if let Ok(index) = usize::try_from(index)
                && index < rows.len()
            {
                rows.remove(index);
                // As the program's handler does: a row's position is its identity, so the list
                // loses its last row and the rows from `index` on take the data behind them.
                push_rows(&families.get_rows(), rows, |fresh| families.set_rows(fresh));
            }
        });
        ui.set_mounted(true);
        pump(0);

        // Whether the keyboard is on the Remove of the first family listed.
        let on_first = || {
            ElementHandle::find_by_accessible_label(&ui, "Remove Family 1")
                .next()
                .is_some_and(|remove| element_holds_keyboard(&ui, &remove))
        };
        let mut presses = 0;
        while !on_first() {
            presses += 1;
            assert!(presses < 60, "Tab never reached the first Remove");
            keys(&ui, "Tab");
        }

        keys(&ui, "Space");
        pump(100);
        assert_eq!(model.get_rows().row_count(), 1);
        assert!(on_first(), "{:?}", focus_path(&ui));
        keys(&ui, "Space");
        pump(100);
        assert_eq!(model.get_rows().row_count(), 0);
        assert!(holds_focus(
            &ui,
            "MaterialInclusionFamilies::add-family-button"
        ));
    });
}

/// The Simple interface shows the section of a material that has families or a structure, and
/// taking the last of it away leaves the control the cutter just used. A section opened without
/// any stays hidden. Fails when the section goes with its last value.
#[test]
fn a_section_emptied_in_the_simple_interface_stays_until_the_dialog_closes() {
    on_ui_thread(|| {
        let ui = families_unit();
        ui.global::<PreferencesModel>().set_simple_mode(true);
        let model = ui.global::<InclusionFamiliesModel>();
        model.set_max_families(4);
        let weak = ui.as_weak();
        model.on_remove_family(move |_| {
            let Some(ui) = weak.upgrade() else { return };
            let families = ui.global::<InclusionFamiliesModel>();
            push_rows(&families.get_rows(), Vec::new(), |fresh| {
                families.set_rows(fresh);
            });
        });
        ui.set_mounted(true);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Remove Family 1"));
        pump(100);
        assert_eq!(model.get_rows().row_count(), 0);
        assert_eq!(controls(&ui, AccessibleRole::Button, "Add Family"), 1);
        assert!(holds_focus(
            &ui,
            "MaterialInclusionFamilies::add-family-button"
        ));

        // The dialog opened again on a material without families.
        ui.set_mounted(false);
        pump(0);
        ui.set_mounted(true);
        pump(0);
        assert_eq!(controls(&ui, AccessibleRole::Button, "Add Family"), 0);
    });
    on_ui_thread(|| {
        let ui = structure_unit();
        ui.set_mounted(false);
        ui.global::<PreferencesModel>().set_simple_mode(true);
        let model = ui.global::<StructureParamsModel>();
        model.set_enabled(true);
        ui.set_mounted(true);
        pump(0);
        tick(&ui, "Play-of-Color");
        pump(100);
        assert!(!model.get_enabled());
        tick(&ui, "Play-of-Color");
        pump(100);
        assert!(model.get_enabled(), "the box is still there to tick");

        model.set_enabled(false);
        ui.set_mounted(false);
        pump(0);
        ui.set_mounted(true);
        pump(0);
        assert!(!exists(&ui, "Play-of-Color"));
    });
}

#[test]
fn a_changed_family_marks_the_section_as_edited() {
    on_ui_thread(|| {
        let ui = families_unit();
        ui.set_mounted(true);
        pump(0);
        assert!(exists(&ui, "unchanged"));
        let rows = ui.global::<InclusionFamiliesModel>().get_rows();
        let density = || find(&ui, AccessibleRole::Slider, "Family 1 Density");

        density().invoke_accessible_increment_action();
        pump(0);
        assert!(exists(&ui, "edited"));
        let strength = rows.row_data(0).expect("one row").strength;
        assert!((strength - 0.21).abs() < 1e-4, "{strength}");

        density().invoke_accessible_decrement_action();
        pump(0);
        assert!(exists(&ui, "unchanged"));

        let turn_to = |dir: i32| {
            let mut row = rows.row_data(0).expect("one row");
            row.dir = dir;
            rows.set_row_data(0, row);
            pump(0);
        };
        turn_to(3);
        assert!(exists(&ui, "tilted"));
        assert!(exists(&ui, "edited"));
        turn_to(0);
        assert!(!exists(&ui, "tilted"));
        assert!(exists(&ui, "unchanged"));
    });
}
