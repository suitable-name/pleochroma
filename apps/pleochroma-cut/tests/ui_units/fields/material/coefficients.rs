//! The typed coefficients of the Material Editor: each model keeps its own numbers, old numbers
//! come back only while they belong to the values on screen, and a template says when it loaded.

use std::{cell::RefCell, rc::Rc};

use crate::support::{overwrite, pick, pick_entry};
use pleochroma_cut_ui_units::{
    AccessibleRole, AxisCurvesModel, AxisCurvesUnit, Calls, DispersionEditorModel, DispersionUnit,
    DispersionView, MaterialRulesModel, MaterialTemplateView, PhysicscolorModel, PreferencesModel,
    TemplateSelectorUnit, Zoning, click, exists, find, keys, on_ui_thread, pump, type_text, wheel,
};
use pleochroma_editor::material_editor::{
    TEMPLATES, apply_template,
    curves::{BIAXIAL_NOTE, CURVE_FOR_LABELS, EXTRAORDINARY_RAY, readout_line, seeded},
    dispersion::{
        AxisRay, COPY_PROMPT, FIELD_COUNT, KIND_LABELS, KindTexts, ModelKind, Readout,
        axis_copied_texts, axis_copy_options, cauchy_seed_texts, copied_texts, copy_options,
        formula, texts_still_fit,
    },
    prefill, template_labels,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

fn string_model<S: AsRef<str>>(items: &[S]) -> ModelRc<SharedString> {
    let items: Vec<SharedString> = items.iter().map(|item| item.as_ref().into()).collect();
    ModelRc::new(VecModel::from(items))
}

fn owned(model: &ModelRc<SharedString>) -> Vec<String> {
    model.iter().map(String::from).collect()
}

fn kind_of(index: i32) -> ModelKind {
    ModelKind::from_index(index).unwrap_or(ModelKind::Cauchy)
}

/// What the section's signature shows for the list index `kind` and these fields.
fn signature(kind: i32, texts: &[String]) -> String {
    format!("c|{kind}|{}", texts.join("|"))
}

/// The six fields of the Cauchy seed of these two numbers.
fn cauchy(index: f32, dispersion: f32) -> Vec<String> {
    let mut texts = cauchy_seed_texts(index, dispersion);
    texts.resize(FIELD_COUNT, String::new());
    texts
}

fn view_of(readout: Readout) -> DispersionView {
    DispersionView {
        valid: readout.valid,
        labels: string_model(&readout.labels),
        placeholders: string_model(&readout.placeholders),
        field_errors: string_model(&readout.field_errors),
        hint: readout.hint.into(),
        model_error: readout.model_error.into(),
        warnings: string_model(&readout.warnings),
        n_d: readout.n_d.into(),
        n_f: readout.n_f.into(),
        n_c: readout.n_c.into(),
        delta: readout.delta.into(),
        abbe: readout.abbe.into(),
        n_d_value: readout.n_d_value,
        delta_value: readout.delta_value,
        curve: readout.curve.into(),
        curve_top: readout.curve_top.into(),
        curve_bottom: readout.curve_bottom.into(),
        model_json: readout.model_json.into(),
    }
}

/// The shared rules behind `DispersionEditorModel`, as the app registers them.
pub fn answer_dispersion(model: &DispersionEditorModel<'_>) {
    model.set_kind_labels(string_model(&KIND_LABELS));
    model.on_formula(|kind| formula(kind_of(kind)).into());
    model.on_evaluate(|kind, texts| view_of(Readout::new(kind_of(kind), &owned(&texts))));
    model.on_copy_options(|kind| string_model(&copy_options(kind_of(kind))));
    model.on_coefficient(|kind, name, index| {
        let texts = copied_texts(kind_of(kind), &name);
        let index = usize::try_from(index).unwrap_or(usize::MAX);
        texts
            .get(index)
            .map_or_else(SharedString::default, std::convert::Into::into)
    });
    model.on_cauchy_seed(|refractive_index, dispersion, index| {
        let texts = cauchy_seed_texts(refractive_index, dispersion);
        let index = usize::try_from(index).unwrap_or(usize::MAX);
        texts
            .get(index)
            .map_or_else(SharedString::default, std::convert::Into::into)
    });
    model.on_texts_still_fit(|texts, left_at, now| {
        let left_at: Vec<f32> = left_at.iter().collect();
        let now: Vec<f32> = now.iter().collect();
        texts_still_fit(&owned(&texts), &left_at, &now)
    });
    let kept = Rc::new(RefCell::new(KindTexts::default()));
    let store = Rc::clone(&kept);
    model.on_switch_kind(move |curve, to, fields| {
        let curve = usize::try_from(curve).expect("a curve of the dialog");
        let texts = store
            .borrow_mut()
            .switch(curve, kind_of(to), &owned(&fields));
        string_model(&texts)
    });
    model.on_curve_refilled(move |curve, kind| {
        let curve = usize::try_from(curve).expect("a curve of the dialog");
        kept.borrow_mut().refilled(curve, kind_of(kind));
    });
}

/// The labels, the seed, the readout and the Copy From lists behind `AxisCurvesModel`.
pub fn answer_axis(model: &AxisCurvesModel<'_>) {
    model.set_curve_for_labels(string_model(&CURVE_FOR_LABELS));
    model.set_extraordinary_ray(EXTRAORDINARY_RAY.into());
    model.set_biaxial_note(BIAXIAL_NOTE.into());
    model.on_seed_text(|index, dispersion, birefringence, delta, character, slot| {
        let mut form = prefill(None).form;
        form.refractive_index = index;
        form.dispersion = dispersion;
        form.birefringence = birefringence;
        form.biaxial_delta_beta_alpha = delta;
        form.optical_character_index = character;
        let seed = seeded(&form);
        let slot = usize::try_from(slot).expect("a field of the section");
        seed.texts
            .get(slot / FIELD_COUNT)
            .and_then(|curve| curve.get(slot % FIELD_COUNT))
            .map_or_else(SharedString::default, std::convert::Into::into)
    });
    model.on_readout(|kind, texts| readout_line(kind, &owned(&texts)).into());
    model.on_copy_options(|ray, kind| {
        let ray = AxisRay::from_index(ray).expect("a ray of the section");
        string_model(&axis_copy_options(ray, kind_of(kind)))
    });
    model.on_coefficient(|ray, kind, name, field| {
        let ray = AxisRay::from_index(ray).expect("a ray of the section");
        let texts = axis_copied_texts(ray, kind_of(kind), &name);
        let field = usize::try_from(field).unwrap_or(usize::MAX);
        texts
            .get(field)
            .map_or_else(SharedString::default, std::convert::Into::into)
    });
}

/// The Refractive Index Curve section in the Advanced interface, not mounted yet.
fn dispersion_unit() -> DispersionUnit {
    let ui = DispersionUnit::new().expect("the unit is built");
    ui.global::<PreferencesModel>().set_simple_mode(false);
    answer_dispersion(&ui.global::<DispersionEditorModel>());
    ui
}

/// The per-axis curves section in the Advanced interface, not mounted yet.
fn axis_unit() -> AxisCurvesUnit {
    let ui = AxisCurvesUnit::new().expect("the unit is built");
    ui.global::<PreferencesModel>().set_simple_mode(false);
    answer_dispersion(&ui.global::<DispersionEditorModel>());
    answer_axis(&ui.global::<AxisCurvesModel>());
    ui
}

fn press<C: ComponentHandle>(ui: &C, segment: &str) {
    click(&find(ui, AccessibleRole::RadioButton, segment));
    pump(0);
}

fn field_reads<C: ComponentHandle>(ui: &C, field: &str) -> String {
    find(ui, AccessibleRole::TextInput, field)
        .accessible_value()
        .map_or_default(String::from)
}

fn list_reads<C: ComponentHandle>(ui: &C, list: &str) -> String {
    find(ui, AccessibleRole::Combobox, list)
        .accessible_value()
        .map_or_default(String::from)
}

#[track_caller]
fn shows<C: ComponentHandle>(ui: &C, text: &str) {
    assert!(exists(ui, text), "{text:?} is not shown");
}

#[test]
fn picking_the_chosen_model_again_keeps_the_numbers() {
    on_ui_thread(|| {
        const LIST: &str = "Dispersion Model";
        let ui = dispersion_unit();
        let glass = copied_texts(ModelKind::Sellmeier3, "Glass (N-BK7)");
        let model = ui.global::<DispersionEditorModel>();
        model.set_prefill_mode(1);
        model.set_prefill_kind(1);
        model.set_prefill_texts(string_model(&glass));
        ui.set_mounted(true);
        pump(0);
        let blank = vec![String::new(); FIELD_COUNT];
        let start = signature(1, &glass);
        shows(&ui, &start);

        pick_entry(&ui, LIST, "Sellmeier, 3 Terms");
        shows(&ui, &start);

        pick(&ui, LIST, -1);
        shows(&ui, &signature(0, &blank));
        pick(&ui, LIST, 1);
        shows(&ui, &start);

        pick(&ui, LIST, 1);
        shows(&ui, &signature(2, &blank));
        keys(&ui, "Down");
        pump(600);
        shows(&ui, &signature(2, &blank));
        wheel(&find(&ui, AccessibleRole::Combobox, LIST), -30.0);
        pump(600);
        shows(&ui, &signature(2, &blank));
        click(&find(&ui, AccessibleRole::TextInput, "Coefficient A"));
        type_text(&ui, "1.5");
        pump(600);
        let mut typed = blank.clone();
        "1.5".clone_into(&mut typed[0]);
        shows(&ui, &signature(2, &typed));

        pick(&ui, LIST, -1);
        shows(&ui, &start);
        pick(&ui, LIST, 1);
        shows(&ui, &signature(2, &typed));
        pick(&ui, LIST, -1);
        shows(&ui, &start);

        ui.set_replaced(1);
        pump(0);
        let mut written = glass;
        "9".clone_into(&mut written[0]);
        let written = signature(0, &written);
        shows(&ui, &written);
        pick(&ui, LIST, 2);
        shows(&ui, &signature(2, &blank));
        pick(&ui, LIST, -2);
        shows(&ui, &written);
    });
}

#[test]
fn the_curve_of_a_ray_keeps_the_numbers_of_each_model() {
    on_ui_thread(|| {
        const LIST: &str = "Axis Curve Model";
        let ui = axis_unit();
        ui.set_character_idx(3);
        let axis = ui.global::<AxisCurvesModel>();
        let mut start = vec![String::new(); 2 * FIELD_COUNT];
        for (slot, text) in [
            (0, "1.7"),
            (1, "0.006"),
            (2, "0"),
            (6, "1.8"),
            (7, "0.007"),
            (8, "0"),
        ] {
            text.clone_into(&mut start[slot]);
        }
        axis.set_mode(1);
        axis.set_kinds(ModelRc::new(VecModel::from(vec![2, 2])));
        axis.set_texts(string_model(&start));
        ui.set_mounted(true);
        pump(0);
        let kinds = || axis.get_kinds().iter().collect::<Vec<i32>>();
        let texts = || owned(&axis.get_texts());

        pick_entry(&ui, LIST, "Cauchy");
        assert_eq!(kinds(), [2, 2]);
        assert_eq!(texts(), start);

        pick(&ui, LIST, -1);
        assert_eq!(kinds(), [1, 2]);
        assert_eq!(texts()[..6], [""; 6]);
        assert_eq!(texts()[6..], start[6..]);
        pick(&ui, LIST, 1);
        assert_eq!(kinds(), [2, 2]);
        assert_eq!(texts(), start);
        assert_eq!(field_reads(&ui, "Axis Curve Coefficient A"), "1.7");
        let coefficient = find(&ui, AccessibleRole::TextInput, "Axis Curve Coefficient A");
        assert_eq!(
            coefficient.accessible_description().as_deref(),
            Some("A coefficient of this ray's curve, in the equation above.")
        );

        pick(&ui, "Curve For", 1);
        pick(&ui, LIST, -1);
        assert_eq!(kinds(), [2, 1]);
        assert_eq!(texts()[6..], [""; 6]);
        assert_eq!(texts()[..6], start[..6]);
        pick(&ui, LIST, 1);
        assert_eq!(kinds(), [2, 2]);
        assert_eq!(texts(), start);
    });
}

/// In the Simple interface the switch of a material with typed numbers stays after they are
/// left, and brings them back; a material without them shows no switch. Fails when the switch
/// goes with the mode.
#[test]
fn leaving_typed_numbers_in_the_simple_interface_can_be_taken_back() {
    on_ui_thread(|| {
        let ui = dispersion_unit();
        ui.global::<PreferencesModel>().set_simple_mode(true);
        let glass = copied_texts(ModelKind::Sellmeier3, "Glass (N-BK7)");
        let model = ui.global::<DispersionEditorModel>();
        model.set_prefill_mode(1);
        model.set_prefill_kind(1);
        model.set_prefill_texts(string_model(&glass));
        ui.set_mounted(true);
        pump(0);
        press(&ui, "Simple");
        shows(&ui, "s");
        press(&ui, "Coefficients");
        shows(&ui, &signature(1, &glass));

        ui.set_mounted(false);
        pump(0);
        model.set_prefill_mode(0);
        ui.set_mounted(true);
        pump(0);
        assert!(!exists(&ui, "Coefficients"));
    });
    on_ui_thread(|| {
        let ui = axis_unit();
        ui.global::<PreferencesModel>().set_simple_mode(true);
        let axis = ui.global::<AxisCurvesModel>();
        let mut start = vec![String::new(); 2 * FIELD_COUNT];
        for (slot, text) in [(0, "1.7"), (1, "0.006"), (2, "0")] {
            text.clone_into(&mut start[slot]);
        }
        axis.set_mode(1);
        axis.set_kinds(ModelRc::new(VecModel::from(vec![2, 2])));
        axis.set_texts(string_model(&start));
        ui.set_mounted(true);
        pump(0);
        press(&ui, "Simple");
        assert_eq!(axis.get_mode(), 0);
        press(&ui, "Curves");
        assert_eq!(axis.get_mode(), 1);
        assert_eq!(owned(&axis.get_texts()), start);

        ui.set_mounted(false);
        pump(0);
        axis.set_mode(0);
        ui.set_mounted(true);
        pump(0);
        assert!(!exists(&ui, "Curves"));
    });
}

/// The six fields the Copy From entry `name` of `ray` fills (three-term Sellmeier).
fn ray_curve(ray: AxisRay, name: &str) -> Vec<String> {
    let texts = axis_copied_texts(ray, ModelKind::Sellmeier3, name);
    assert_eq!(texts.len(), FIELD_COUNT, "{name}");
    texts
}

#[test]
fn a_ray_takes_the_curve_of_a_built_in_material() {
    on_ui_thread(|| {
        const COPY: &str = "Copy This Ray's Coefficients from a Built-In Material";
        let ui = axis_unit();
        let axis = ui.global::<AxisCurvesModel>();
        axis.set_mode(1);
        axis.set_kinds(ModelRc::new(VecModel::from(vec![1, 2])));
        axis.set_texts(string_model(&vec![String::new(); 2 * FIELD_COUNT]));
        ui.set_mounted(true);
        pump(0);
        let texts = || owned(&axis.get_texts());
        let filled = owned(&axis.get_filled_texts());

        pick_entry(&ui, COPY, "Sapphire");
        let sapphire = ray_curve(AxisRay::Extraordinary, "Sapphire");
        assert_eq!(texts()[..FIELD_COUNT], sapphire);
        assert_eq!(owned(&axis.get_filled_texts()), filled);
        assert_eq!(list_reads(&ui, COPY), COPY_PROMPT);
        shows(&ui, formula(ModelKind::Sellmeier3));

        let copied = texts();
        pick_entry(&ui, COPY, COPY_PROMPT);
        assert_eq!(texts(), copied);

        pick(&ui, "Axis Curve Model", -1);
        assert!(!exists(&ui, COPY));
        shows(&ui, formula(ModelKind::Sellmeier1));

        ui.set_character_idx(3);
        axis.set_kinds(ModelRc::new(VecModel::from(vec![1, 1])));
        pump(0);
        pick(&ui, "Curve For", 1);
        let before = texts();
        pick_entry(&ui, COPY, "Alexandrite");
        let gamma = ray_curve(AxisRay::Gamma, "Alexandrite");
        assert_eq!(texts()[FIELD_COUNT..], gamma);
        assert_eq!(texts()[..FIELD_COUNT], before[..FIELD_COUNT]);

        pick(&ui, "Curve For", -1);
        pick_entry(&ui, COPY, "Alexandrite");
        let alpha = ray_curve(AxisRay::Alpha, "Alexandrite");
        assert_eq!(texts()[..FIELD_COUNT], alpha);
        assert_eq!(texts()[FIELD_COUNT..], gamma);
    });
}

#[test]
fn a_template_replaces_typed_coefficients() {
    on_ui_thread(|| {
        const LIST: &str = "Dispersion Model";
        let ui = dispersion_unit();
        ui.set_mounted(true);
        pump(0);

        press(&ui, "Coefficients");
        let first = signature(2, &cauchy(2.417, 0.0256));
        shows(&ui, &first);
        shows(&ui, "2.4170");
        shows(&ui, "now 2.417");

        press(&ui, "Simple");
        press(&ui, "Coefficients");
        shows(&ui, &first);

        press(&ui, "Simple");
        ui.set_ri_val(1.768);
        ui.set_disp_val(0.0106);
        pump(0);
        press(&ui, "Simple");
        press(&ui, "Coefficients");
        shows(&ui, "1.7680");
        shows(&ui, "now 1.768");
        assert_eq!(list_reads(&ui, LIST), "Cauchy");

        overwrite(&ui, "Coefficient A", "1.7x");
        press(&ui, "Simple");
        press(&ui, "Coefficients");
        assert_eq!(field_reads(&ui, "Coefficient A"), "1.7x");
        shows(&ui, "now 1.768");

        ui.set_resets(1);
        pump(0);
        ui.set_ri_val(2.417);
        ui.set_disp_val(0.0256);
        pump(0);
        press(&ui, "Coefficients");
        shows(&ui, "2.4170");
        shows(&ui, &first);
        press(&ui, "Coefficients");
        shows(&ui, &first);

        pick(&ui, LIST, -1);
        overwrite(&ui, "Coefficient B3", "9");
        press(&ui, "Simple");
        ui.set_ri_val(1.5);
        pump(0);
        press(&ui, "Coefficients");
        assert_eq!(list_reads(&ui, LIST), "Cauchy");
        shows(&ui, "1.5000");
        let mut seed = cauchy(1.5, 0.0256);
        let seeded_signature = signature(2, &seed);
        assert!(seeded_signature.ends_with("|||"), "{seeded_signature}");
        shows(&ui, &seeded_signature);

        press(&ui, "Simple");
        ui.set_replaced(1);
        pump(0);
        press(&ui, "Coefficients");
        "9".clone_into(&mut seed[0]);
        shows(&ui, &signature(0, &seed));
        assert_eq!(list_reads(&ui, LIST), "Sellmeier, 1 Term");
    });
}

#[test]
fn the_simple_numbers_take_the_typed_curve_inside_their_range() {
    on_ui_thread(|| {
        let ui = dispersion_unit();
        ui.set_mounted(true);
        pump(0);
        let type_cauchy = |values: [&str; 3]| {
            let labels = [
                "Coefficient A",
                "Coefficient B (\u{b5}m\u{b2})",
                "Coefficient C (\u{b5}m\u{2074})",
            ];
            for (label, value) in labels.into_iter().zip(values) {
                overwrite(&ui, label, value);
            }
        };

        press(&ui, "Coefficients");
        type_cauchy(["1.7", "0.006", "0"]);
        shows(&ui, "now 1.717");
        press(&ui, "Simple");
        let expected = Readout::new(ModelKind::Cauchy, &["1.7", "0.006", "0"].map(str::to_owned));
        assert!((ui.get_ri_val() - expected.n_d_value).abs() < 1e-6);
        assert!((ui.get_disp_val() - expected.delta_value).abs() < 1e-6);

        press(&ui, "Coefficients");
        type_cauchy(["5", "0", "0"]);
        press(&ui, "Simple");
        assert_eq!(ui.get_ri_val().to_bits(), 3.2_f32.to_bits());
        assert_eq!(ui.get_disp_val().to_bits(), 0.0_f32.to_bits());

        press(&ui, "Coefficients");
        overwrite(&ui, "Coefficient A", "abc");
        press(&ui, "Simple");
        assert_eq!(ui.get_ri_val().to_bits(), 3.2_f32.to_bits());
        assert_eq!(ui.get_disp_val().to_bits(), 0.0_f32.to_bits());
    });
}

/// The texts of both curves when the first holds the seed of `first` and the second that of
/// `second` (blank without one).
fn seeds(first: f32, second: Option<f32>, dispersion: f32) -> Vec<String> {
    let mut texts = cauchy(first, dispersion);
    texts.extend(second.map_or_else(
        || vec![String::new(); FIELD_COUNT],
        |index| cauchy(index, dispersion),
    ));
    texts
}

#[test]
fn a_ray_curve_starts_from_the_curve_that_is_typed() {
    on_ui_thread(|| {
        const FIELD: &str = "Axis Curve Coefficient A";
        let ui = axis_unit();
        ui.set_ri_val(1.5167);
        ui.set_disp_val(0.0081);
        ui.set_biref_val(0.01);
        ui.set_mounted(true);
        pump(0);
        let axis = ui.global::<AxisCurvesModel>();
        let texts = || owned(&axis.get_texts());
        let again = |change: &dyn Fn()| {
            press(&ui, "Simple");
            change();
            pump(0);
            press(&ui, "Curves");
            pump(600);
        };

        press(&ui, "Curves");
        pump(600);
        let first = seeds(1.5167_f32 + 0.01, None, 0.0081);
        assert_eq!(texts(), first);
        let line = readout_line(2, &first[..FIELD_COUNT]);
        assert!(line.starts_with("nd 1.5267"), "{line}");
        shows(&ui, &line);

        again(&|| {});
        assert_eq!(texts(), first);

        again(&|| ui.set_ri_val(1.6));
        assert_eq!(texts(), seeds(1.6_f32 + 0.01, None, 0.0081));
        again(&|| ui.set_disp_val(0.02));
        assert_eq!(texts(), seeds(1.6_f32 + 0.01, None, 0.02));
        again(&|| ui.set_biref_val(0.02));
        assert_eq!(texts(), seeds(1.6_f32 + 0.02, None, 0.02));

        overwrite(&ui, FIELD, "1.9");
        again(&|| ui.set_character_idx(2));
        assert_eq!(texts()[0], "1.9", "the optic sign is no part of the seed");

        again(&|| {
            ui.set_character_idx(3);
            ui.set_delta_val(0.004);
        });
        let alpha = 1.6_f32 - 0.004;
        let both = seeds(alpha, Some(alpha + 0.02), 0.02);
        assert_eq!(texts(), both);
        assert_eq!(owned(&axis.get_filled_texts()), both);

        overwrite(&ui, FIELD, "1.9");
        ui.set_resets(1);
        pump(0);
        press(&ui, "Curves");
        pump(600);
        assert_eq!(texts(), both);
    });
}

/// The template selector with the shared templates behind `MaterialRulesModel`.
fn selector_unit() -> TemplateSelectorUnit {
    let ui = TemplateSelectorUnit::new().expect("the unit is built");
    let rules = ui.global::<MaterialRulesModel>();
    rules.set_template_labels(string_model(&template_labels()));
    let index_of = |label: &str| {
        TEMPLATES
            .iter()
            .position(|template| template.label == label)
    };
    rules.on_template(move |label| {
        let mut form = prefill(None).form;
        let found = index_of(&label).is_some_and(|index| apply_template(index, &mut form));
        MaterialTemplateView {
            found,
            name: form.name.into(),
            ri: form.refractive_index,
            disp: form.dispersion,
            biref: form.birefringence,
            color_idx: form.color_index,
            crystal_system_idx: form.crystal_system_index,
            optical_character_idx: form.optical_character_index,
            biaxial_delta: form.biaxial_delta_beta_alpha,
        }
    });
    rules.on_template_index(move |label| {
        index_of(&label)
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(-1)
    });
    ui.global::<PhysicscolorModel>()
        .on_color_preset_chosen(|index| index);
    ui
}

/// Both ways to a template, the list and the Material Reference's, tell the pattern section its
/// name once, after the color editor was told; a name that is no entry tells neither.
#[test]
fn both_ways_to_a_template_tell_the_name() {
    on_ui_thread(|| {
        let ui = selector_unit();
        let told = Rc::new(RefCell::new(Vec::<String>::new()));
        let selected = Rc::clone(&told);
        ui.global::<PhysicscolorModel>()
            .on_template_selected(move |name| {
                selected.borrow_mut().push(format!("selected {name}"));
            });
        let chosen = Rc::clone(&told);
        ui.global::<Zoning>().on_template_chosen(move |name| {
            chosen.borrow_mut().push(format!("chosen {name}"));
        });

        pick_entry(&ui, "Preset Template", "Ruby");
        assert_eq!(told.take(), ["selected Ruby", "chosen Ruby"]);
        ui.invoke_choose("Custom".into());
        assert_eq!(told.take(), ["selected Custom", "chosen Custom"]);
        ui.invoke_choose("Nothing".into());
        assert_eq!(told.take(), [] as [String; 0]);
    });
}

#[test]
fn the_custom_template_changes_nothing_and_the_same_gem_loads_again() {
    on_ui_thread(|| {
        const LIST: &str = "Preset Template";
        let ui = selector_unit();
        let loaded = Calls::<()>::default();
        let sink = loaded.sink();
        ui.on_loaded(move || sink(()));
        let came = || loaded.take().len();

        pick_entry(&ui, LIST, "Ruby");
        assert_eq!(came(), 1);
        pick_entry(&ui, LIST, "Ruby");
        assert_eq!(came(), 1);
        pick_entry(&ui, LIST, "Custom");
        assert_eq!(came(), 0);
        assert_eq!(ui.get_mat_name(), "Custom Ruby");
        assert_eq!(ui.get_ri_val().to_bits(), 1.768_f32.to_bits());
        ui.invoke_choose("No Such Stone".into());
        assert_eq!(came(), 0);
        ui.invoke_choose("Sapphire".into());
        assert_eq!(came(), 1);
        assert_eq!(ui.get_mat_name(), "Custom Sapphire");
        assert_eq!(ui.get_ri_val().to_bits(), 1.768_f32.to_bits());
    });
}
