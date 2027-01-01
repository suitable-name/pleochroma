//! The window's buttons that act on the rest of the app: Preview As, Edit Material, Duplicate as
//! Custom and Use for Design. Each one goes through the path the Stone tab and the Material Editor already
//! use, so undo, the preview badge and the toasts behave exactly as they do there.

use super::{
    Host, ShownDetail, answer, known_variant,
    refresh::{self, Then},
    with_host,
};
use crate::{
    EditorModel, MainWindow, ViewportModel,
    gui::{
        background::Lost,
        commands,
        messages::{self, MessageKind},
        optics::color_variant_store::load_user_color_variant,
        render::material::ExplicitApply,
        vault_desk,
    },
};
use pleochroma::{
    cast::f64_to_f32,
    optics::materials::{
        GemMaterial, OpticalCharacter,
        variants::{ColorVariant, built_in_variants},
    },
};
use pleochroma_cut_core::material::{
    VariantChoice, built_in_material_by_exact_name, built_in_specific_gravity,
};
use pleochroma_editor::{
    material_editor::{
        TEMPLATES,
        form::{crystal_system_to_index, optical_character_to_index},
    },
    material_reference::MaterialDetail,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::rc::Rc;

/// Whether an editable design is open on the viewport: the only case in which Use for Design
/// can change anything.
#[must_use]
pub(super) fn design_is_open(ui: &MainWindow) -> bool {
    ui.global::<EditorModel>().get_has_design()
        && ui.global::<ViewportModel>().get_shows_editor_design()
}

/// The stone width of the open design in millimeters, 0 when no design is open or its girdle
/// width is not a plain positive number.
#[must_use]
pub(super) fn design_width_mm(ui: &MainWindow) -> f64 {
    if !design_is_open(ui) {
        return 0.0;
    }
    ui.global::<EditorModel>()
        .get_design_girdle_diameter_text()
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|width| width.is_finite() && *width > 0.0)
        .unwrap_or(0.0)
}

/// The material the Material Reference opens on when none is named: the open design's own
/// material, else the one the viewport shows.
#[must_use]
pub(super) fn current_material(ui: &MainWindow) -> String {
    let viewport = ui.global::<ViewportModel>();
    let design = viewport.get_design_material_name();
    if design_is_open(ui) && !design.is_empty() {
        return design.to_string();
    }
    viewport.get_traced_material_name().to_string()
}

/// "Preview As": shows `name` in the viewport without touching the design. A library design
/// takes it as its view selection, as the Stone tab's material pick does.
///
/// The Material Reference is its own window, so the main window may be on the Cutting
/// Instructions or the Files tab, where no viewport shows: the Design place is brought forward
/// (as it was left; the Design place is never locked by a guide).
pub(super) fn preview_as(ui: &MainWindow, name: &str) {
    let viewport = ui.global::<ViewportModel>();
    let name = SharedString::from(name);
    if viewport.get_shows_editor_design() {
        viewport.invoke_preview_material_chosen(name);
    } else {
        viewport.invoke_library_material_chosen(name);
    }
    commands::show_tab(ui, commands::TAB_3D);
}

/// The Load Preset Template entry of the Material Editor that starts from the material `name`,
/// if the shared list ([`TEMPLATES`]) has one. Its first entry, "Custom", starts from nothing.
#[must_use]
fn editor_template_for(name: &str) -> Option<&'static str> {
    TEMPLATES
        .iter()
        .skip(1)
        .map(|template| template.label)
        .find(|label| label.eq_ignore_ascii_case(name.trim()))
}

/// The three starts "Duplicate as Custom..." takes, by what the material is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DuplicateCase {
    /// One of the Load Preset Template entries, named here: the editor loads it as if it had
    /// been picked.
    Template(&'static str),
    /// Any other built-in material: the editor starts from its Simple optics.
    BuiltIn,
    /// One of the user's own materials: the editor opens on it, under a copy name.
    Custom,
    /// A name that is no material (it was deleted while the window was open).
    Unknown,
}

/// Which start "Duplicate as Custom..." takes for `name`; `is_custom` says it is one of the
/// user's own materials. A custom material comes first: its name can never be a built-in's.
#[must_use]
pub(super) fn duplicate_case(name: &str, is_custom: bool) -> DuplicateCase {
    if is_custom {
        return DuplicateCase::Custom;
    }
    if let Some(template) = editor_template_for(name) {
        return DuplicateCase::Template(template);
    }
    if built_in_material_by_exact_name(name.trim()).is_some() {
        DuplicateCase::BuiltIn
    } else {
        DuplicateCase::Unknown
    }
}

/// The name a copy of the custom material `name` starts under.
#[must_use]
pub(super) fn copy_name(name: &str) -> String {
    format!("{name} Copy")
}

/// The name a new material that starts from the built-in `name` begins with.
#[must_use]
pub(super) fn built_in_start_name(name: &str) -> String {
    format!("Custom {name}")
}

/// What the Material Editor is opened on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct EditorStart {
    /// The material whose values, gem data, zones and saved colors fill the editor.
    pub(super) source: String,
    /// The name of a new material; "" when the source itself is edited.
    pub(super) new_name: String,
    /// The values are a copy of a saved material.
    pub(super) as_copy: bool,
    /// The Load Preset Template entry loaded over the values, "" for none.
    pub(super) template: &'static str,
}

/// The start "Duplicate as Custom..." takes; `None` for a name that is no material.
#[must_use]
pub(super) fn duplicate_start(name: &str, custom_name: Option<&str>) -> Option<EditorStart> {
    let start = match duplicate_case(name, custom_name.is_some()) {
        DuplicateCase::Template(label) => EditorStart {
            source: label.to_owned(),
            new_name: built_in_start_name(label),
            as_copy: false,
            template: label,
        },
        DuplicateCase::BuiltIn => EditorStart {
            source: name.trim().to_owned(),
            new_name: built_in_start_name(name.trim()),
            as_copy: false,
            template: "",
        },
        DuplicateCase::Custom => {
            let source = custom_name.unwrap_or_else(|| name.trim());
            EditorStart {
                source: source.to_owned(),
                new_name: copy_name(source),
                as_copy: true,
                template: "",
            }
        }
        DuplicateCase::Unknown => return None,
    };
    Some(start)
}

/// The Simple optics of the Material Editor, as one built-in material's own data gives them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct SimpleOptics {
    /// The refractive index at the sodium D line (589.3 nm).
    pub(super) ri: f32,
    /// The dispersion F-C: the index at 486.1 nm minus the index at 656.3 nm.
    pub(super) dispersion: f32,
    /// The birefringence (zero for an isotropic material).
    pub(super) birefringence: f32,
    /// The crystal system's index in the editor's combo.
    pub(super) crystal_system_idx: i32,
    /// The optical character's index in the editor's combo.
    pub(super) optical_character_idx: i32,
    /// The index of the middle ray minus the lowest (zero unless the material is biaxial).
    pub(super) biaxial_delta_beta_alpha: f32,
    /// The representative figure of the built-in; `None` when none is known.
    pub(super) specific_gravity: Option<f32>,
}

/// The Simple optics of `material`, read from its own dispersion model and classification.
#[must_use]
pub(super) fn simple_optics(material: &GemMaterial) -> SimpleOptics {
    let isotropic = material.optical_character == OpticalCharacter::Isotropic;
    SimpleOptics {
        ri: material.dispersion.n_d(),
        dispersion: material.dispersion.delta_f_c(),
        birefringence: if isotropic {
            0.0
        } else {
            material.birefringence_delta
        },
        crystal_system_idx: crystal_system_to_index(material.crystal_system),
        optical_character_idx: optical_character_to_index(material.optical_character),
        biaxial_delta_beta_alpha: material.biaxial_delta_beta_alpha.unwrap_or(0.0),
        specific_gravity: built_in_specific_gravity(&material.name)
            .map(|sg| f64_to_f32(sg.representative)),
    }
}

/// Fills `ViewportModel.selected_custom_material_*` with the Simple optics of the built-in
/// material `name`, when the pre-fill found no saved material of that name. A color is not
/// copied: the editor opens on "Clear".
///
/// Called when the Material Editor opens, after the saved row was looked for.
pub(in crate::gui) fn push_built_in_simple_optics(ui: &MainWindow, name: &str) {
    let viewport = ui.global::<ViewportModel>();
    if viewport.get_selected_custom_material_valid() {
        return;
    }
    let Some(material) = built_in_material_by_exact_name(name.trim()) else {
        return;
    };
    let optics = simple_optics(&material);
    viewport.set_selected_custom_material_valid(true);
    viewport.set_selected_custom_material_ri(optics.ri);
    viewport.set_selected_custom_material_dispersion(optics.dispersion);
    viewport.set_selected_custom_material_birefringence(optics.birefringence);
    // 0 is the field's "not recorded".
    viewport.set_selected_custom_material_specific_gravity(optics.specific_gravity.unwrap_or(0.0));
    viewport.set_selected_custom_material_crystal_system_idx(optics.crystal_system_idx);
    viewport.set_selected_custom_material_optical_character_idx(optics.optical_character_idx);
    viewport.set_selected_custom_material_biaxial_delta_beta_alpha(optics.biaxial_delta_beta_alpha);
    viewport.set_selected_custom_material_color_idx(0);
    viewport.set_selected_custom_material_rgb(ModelRc::new(VecModel::from(vec![0.0_f32; 3])));
    viewport.set_selected_custom_material_color_recipe_json(SharedString::default());
}

/// Opens the Material Editor on the material of `start` instead of the design's and brings the
/// main window forward. This is the only way the Material Reference asks for the editor, so
/// every start names its source.
fn open_editor_on(ui: &MainWindow, start: &EditorStart) {
    ui.global::<ViewportModel>().invoke_open_material_editor_on(
        start.source.as_str().into(),
        start.new_name.as_str().into(),
        start.as_copy,
        start.template.into(),
    );
    crate::gui::window_front::bring_main_forward(ui);
}

/// Whether the Material Editor is already open; if so the cutter is told to close it first.
fn editor_is_busy(ui: &MainWindow) -> bool {
    let busy = ui.global::<ViewportModel>().get_material_editor_open();
    if busy {
        crate::gui::window_front::bring_main_forward(ui);
        messages::tell_in(
            ui,
            "The Material Editor is already open. Close it first.",
            MessageKind::Info,
        );
    }
    busy
}

/// "Edit Material...": opens the Material Editor on the custom material `custom_name` (the
/// stored spelling), whichever material the open design uses. `None` is a material that is not
/// the user's own, which the buttons never offer.
pub(super) fn edit_material(host: Option<&Host>, ui: &MainWindow, custom_name: Option<&str>) {
    let Some(name) = custom_name else {
        answer(
            host,
            ui,
            "Only your own materials can be edited. Use Duplicate as Custom... for this one.",
            MessageKind::Info,
        );
        return;
    };
    if !editor_is_busy(ui) {
        let start = EditorStart {
            source: name.to_owned(),
            new_name: String::new(),
            as_copy: false,
            template: "",
        };
        open_editor_on(ui, &start);
    }
}

/// What "Duplicate as Custom..." says about the copy of `name`; `None` for a copy of one of
/// the user's own materials, which holds all of it, and for a name that is no material.
#[must_use]
pub(super) fn started_text(name: &str, case: DuplicateCase) -> Option<String> {
    match case {
        DuplicateCase::BuiltIn => Some(format!(
            "Started from {name}: index, dispersion, birefringence, crystal data and specific gravity. Its exact index curve and its color are not copied."
        )),
        DuplicateCase::Template(_) => Some(format!(
            "Started from {name}: the preset's optics and color, and the gem's specific gravity. Its exact index curve is not copied."
        )),
        DuplicateCase::Custom | DuplicateCase::Unknown => None,
    }
}

/// "Duplicate as Custom...": a Load Preset Template material opens on that built-in's values
/// with its template loaded over them; any other built-in opens on its Simple optics under
/// "Custom <Name>"; a custom material (`custom_name`, the stored spelling) opens on itself as
/// "<Name> Copy".
pub(super) fn duplicate_as_custom(
    host: Option<&Host>,
    ui: &MainWindow,
    name: &str,
    custom_name: Option<&str>,
) {
    let Some(start) = duplicate_start(name, custom_name) else {
        answer(
            host,
            ui,
            &format!("{name} is no longer a material."),
            MessageKind::Info,
        );
        return;
    };
    if editor_is_busy(ui) {
        return;
    }
    open_editor_on(ui, &start);
    if let Some(text) = started_text(name.trim(), duplicate_case(name, custom_name.is_some())) {
        messages::tell_in(ui, &text, MessageKind::Info);
    }
}

type ApplyVariant = dyn Fn(&MainWindow, &str, Option<&VariantChoice>) -> ExplicitApply;

crate::gui::window_local::window_local! {
    static APPLY_VARIANT: Option<Rc<ApplyVariant>>, holds: Option::is_some;
}

pub(in crate::gui) fn install_variant_apply(
    apply: impl Fn(&MainWindow, &str, Option<&VariantChoice>) -> ExplicitApply + 'static,
) {
    APPLY_VARIANT.set(Some(Rc::new(apply)));
}

/// What "Use for Design" is asked to apply, as far as the page itself can say.
#[derive(Debug, Clone, PartialEq)]
enum Choice {
    /// The Material Default.
    Default,
    /// A variant the program's data holds.
    BuiltIn(ColorVariant),
    /// A saved variant: the library says whether its row is still `expected`.
    Saved { key: String, expected: ColorVariant },
}

/// Whether `key` names the material's own color: the first entry of the page, when that entry
/// is not one the cutter saved.
#[must_use]
pub(super) fn is_own_color(detail: &MaterialDetail, key: &str) -> bool {
    detail
        .variants
        .first()
        .is_some_and(|first| !first.user && first.key == key)
}

/// The variant with the key `key` of the shown page.
fn choose(material: &GemMaterial, shown: &ShownDetail, key: &str) -> anyhow::Result<Choice> {
    let pick = known_variant(&shown.view, key)
        .ok_or_else(|| anyhow::anyhow!("The selected color is no longer listed"))?;
    if is_own_color(&shown.view, key) {
        return Ok(Choice::Default);
    }
    anyhow::ensure!(material.zoning.is_none(), "This material uses color zones");
    if pick.user {
        let expected = shown
            .saved_variants
            .iter()
            .find(|variant| variant.key == pick.key)
            .ok_or_else(|| anyhow::anyhow!("The selected color is no longer listed"))?;
        return Ok(Choice::Saved {
            key: pick.key.clone(),
            expected: expected.clone(),
        });
    }
    built_in_variants(&material.name)
        .into_iter()
        .find(|variant| variant.key == pick.key)
        .map(Choice::BuiltIn)
        .ok_or_else(|| anyhow::anyhow!("The selected color is no longer available"))
}

/// The saved row as it is now, refused unless it is still the one the page showed.
fn checked_saved(
    expected: &ColorVariant,
    loaded: anyhow::Result<Option<ColorVariant>>,
) -> anyhow::Result<ColorVariant> {
    let current = loaded?
        .ok_or_else(|| anyhow::anyhow!("The selected color was removed. Select another color"))?;
    anyhow::ensure!(
        &current == expected,
        "The selected color changed. Select it again"
    );
    Ok(current)
}

/// Validates the variant and applies it to the design; `None` is the Material Default. `true`
/// when the design took it, and then the Design place is shown.
fn finish_choice(
    ui: &MainWindow,
    material: &GemMaterial,
    choice: Option<&ColorVariant>,
) -> anyhow::Result<bool> {
    let choice = match choice {
        Some(variant) => {
            variant.validate_for(material)?;
            Some(VariantChoice::from_variant(variant))
        }
        None => None,
    };
    let apply = APPLY_VARIANT.with(Clone::clone);
    let accepted = apply
        .is_some_and(|apply| apply(ui, &material.name, choice.as_ref()) == ExplicitApply::Design);
    if accepted {
        commands::show_tab(ui, commands::TAB_3D);
    }
    Ok(accepted)
}

/// Whether the answer about a saved color is still wanted: a design is open, and the page
/// shows the material and the variant (name and key) that were asked about.
fn still_the_choice(design_open: bool, asked: (&str, &str), shown: Option<(&str, &str)>) -> bool {
    design_open && shown == Some(asked)
}

/// The material name and variant key of the details page on screen.
fn shown_choice(host: &Host) -> Option<(String, String)> {
    let session = host.session.borrow();
    if session.page() != super::session::Page::Details {
        return None;
    }
    Some((
        session.selected()?.to_owned(),
        session.variant_key().to_owned(),
    ))
}

/// "Use for Design" on the variant `key` of the page. A saved color is looked up in the
/// library again before it is applied; a second press replaces that question.
pub(super) fn use_variant(host: &Host, ui: &MainWindow, material: GemMaterial, key: &str) {
    if !design_is_open(ui) {
        answer(
            Some(host),
            ui,
            "Open a design to use this color for it.",
            MessageKind::Info,
        );
        refresh::page(host, ui, Then::Stay);
        return;
    }
    let choice = {
        let shown = host.detail.borrow();
        let Some(shown) = shown.as_ref() else {
            return;
        };
        choose(&material, shown, key)
    };
    match choice {
        Err(error) => finish(host, ui, &material, Err(error)),
        Ok(Choice::Default) => finish(host, ui, &material, Ok(None)),
        Ok(Choice::BuiltIn(variant)) => finish(host, ui, &material, Ok(Some(variant))),
        Ok(Choice::Saved { key, expected }) => {
            let Some(asked) = shown_choice(host) else {
                return;
            };
            vault_desk::read(
                &host.window,
                host.variant_question.ask(),
                move |vault| vault.read(|db| load_user_color_variant(db, &key)),
                move |_: &crate::MaterialReferenceWindow, answer| {
                    with_host(|host, ui| {
                        land_saved(host, ui, &material, &asked, &expected, answer);
                    });
                },
            );
        }
    }
}

/// The library's answer about the saved color `expected`.
fn land_saved(
    host: &Host,
    ui: &MainWindow,
    material: &GemMaterial,
    asked: &(String, String),
    expected: &ColorVariant,
    answer: Result<anyhow::Result<Option<ColorVariant>>, Lost>,
) {
    let shown = shown_choice(host);
    let shown = shown
        .as_ref()
        .map(|(name, key)| (name.as_str(), key.as_str()));
    if !still_the_choice(design_is_open(ui), (&asked.0, &asked.1), shown) {
        return;
    }
    match answer {
        Ok(loaded) => finish(
            host,
            ui,
            material,
            checked_saved(expected, loaded).map(Some),
        ),
        Err(lost) => {
            let sentence = lost.sentence("The saved color could not be read");
            messages::tell_in(&host.window, &sentence, MessageKind::Warning);
            refresh::page(host, ui, Then::Stay);
        }
    }
}

/// Applies `variant`, says why it could not be, and asks for the page again unless the design
/// took the color.
fn finish(
    host: &Host,
    ui: &MainWindow,
    material: &GemMaterial,
    variant: anyhow::Result<Option<ColorVariant>>,
) {
    match variant.and_then(|variant| finish_choice(ui, material, variant.as_ref())) {
        Ok(true) => return,
        Ok(false) => {}
        Err(error) => {
            messages::tell_in(&host.window, &format!("{error:#}"), MessageKind::Warning);
        }
    }
    refresh::page(host, ui, Then::Stay);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{commands, optics::color_variant_store::user_color_variants};
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::variants::VariantTensorRows,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::{
        material_lookup::EditorMaterialLookup,
        material_reference::{DetailContext, material_detail_for_variant},
    };
    use pleochroma_vault::{db::sqlite::Database, model::zoning::MaterialColorVariantRow};
    use std::{cell::RefCell, rc::Rc};

    /// The stone width is the design's own: a text that is no positive number, or no open
    /// design, gives 0.
    #[test]
    fn the_other_readers_take_the_designs_own_width() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let editor = ui.global::<EditorModel>();
            editor.set_has_design(true);
            ui.global::<ViewportModel>().set_shows_editor_design(true);
            for (text, width) in [("", 0.0), ("abc", 0.0), ("-1", 0.0), ("6.5000", 6.5)] {
                editor.set_design_girdle_diameter_text(text.into());
                assert_eq!(
                    design_width_mm(&ui).to_bits(),
                    f64::to_bits(width),
                    "{text:?}"
                );
            }
            editor.set_has_design(false);
            assert_eq!(design_width_mm(&ui).to_bits(), 0.0_f64.to_bits());
        });
    }

    #[test]
    fn legacy_duplicate_label_uses_its_key_and_a_stale_row_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let db_path = directory.path().join("vault.sqlite");
        let db = Database::new(db_path.to_str()).unwrap();
        let material = GemMaterial::by_name("Sapphire").unwrap();
        let absorption = AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(420.0, 40.0, 0.1)],
            vec![AbsorptionBand::new(480.0, 40.0, 0.1)],
        );
        let row = MaterialColorVariantRow {
            key: "user.legacy-collision".into(),
            material_name: material.name.clone(),
            label: "Material Default".into(),
            version: 1,
            variant_json: serde_json::json!({
                "unit": "per_mm", "reference_path_mm": 7.0,
                "absorption": VariantTensorRows::from_tensor(&absorption),
            })
            .to_string(),
            created_utc: String::new(),
            updated_utc: String::new(),
        };
        db.save_color_variant(&row).unwrap();
        let context = DetailContext {
            user_variants: user_color_variants(&db, &material.name).unwrap(),
            ..DetailContext::default()
        };
        let lookup = EditorMaterialLookup::new(&[]);
        let mut view =
            material_detail_for_variant(&material.name, &lookup, &context, &row.key).unwrap();
        super::super::refresh::disambiguate_variant_labels(&mut view);
        let index = view
            .variants
            .iter()
            .position(|variant| variant.key == row.key)
            .unwrap();
        assert_ne!(view.variants[index].label, view.variants[0].label);
        let shown = ShownDetail {
            view,
            saved_variants: context.user_variants,
            width_mm: 0.0,
        };
        let Choice::Saved { key, expected } = choose(&material, &shown, &row.key).unwrap() else {
            panic!("a saved variant");
        };
        assert_eq!(key, row.key);
        let built_in = built_in_variants("Sapphire")[1].key.clone();
        let Choice::BuiltIn(variant) = choose(&material, &shown, &built_in).unwrap() else {
            panic!("a built-in variant");
        };
        assert_eq!(variant.key, built_in);
        assert_eq!(
            choose(&material, &shown, "user.gone")
                .unwrap_err()
                .to_string(),
            "The selected color is no longer listed"
        );
        let checked = || checked_saved(&expected, load_user_color_variant(&db, &key));
        assert_eq!(checked().unwrap().key, row.key);
        let own = &shown.view.variants[0].key;
        assert_eq!(choose(&material, &shown, own).unwrap(), Choice::Default);
        db.rename_color_variant_label(&row.key, "Renamed").unwrap();
        assert_eq!(
            checked().unwrap_err().to_string(),
            "The selected color changed. Select it again"
        );
        db.delete_color_variant(&row.key).unwrap();
        assert_eq!(
            checked().unwrap_err().to_string(),
            "The selected color was removed. Select another color"
        );
        assert_eq!(
            checked_saved(&expected, Err(anyhow::anyhow!("disk")))
                .unwrap_err()
                .to_string(),
            "disk"
        );
    }

    /// The page of Sapphire with no saved variant.
    fn sapphire_page() -> ShownDetail {
        let lookup = EditorMaterialLookup::new(&[]);
        ShownDetail {
            view: material_detail_for_variant("Sapphire", &lookup, &DetailContext::default(), "")
                .unwrap(),
            saved_variants: Vec::new(),
            width_mm: 0.0,
        }
    }

    #[test]
    fn each_kind_of_color_is_chosen_without_the_library() {
        let material = GemMaterial::by_name("Sapphire").unwrap();
        let mut shown = sapphire_page();
        let own = shown.view.variants[0].key.clone();
        assert_eq!(choose(&material, &shown, &own).unwrap(), Choice::Default);
        let built_in = built_in_variants("Sapphire")[1].key.clone();
        let Choice::BuiltIn(variant) = choose(&material, &shown, &built_in).unwrap() else {
            panic!("a built-in variant");
        };
        assert_eq!(variant.key, built_in);
        let refused = |material: &GemMaterial, shown: &ShownDetail, key: &str| {
            choose(material, shown, key).unwrap_err().to_string()
        };
        assert_eq!(
            refused(&material, &shown, "user.gone"),
            "The selected color is no longer listed"
        );
        let mut zoned = material.clone();
        zoned.zoning = Some(pleochroma::optics::materials::ametrine_zoning());
        assert_eq!(
            refused(&zoned, &shown, &built_in),
            "This material uses color zones"
        );
        shown.view.variants[1].key = "gone".to_owned();
        assert_eq!(
            refused(&material, &shown, "gone"),
            "The selected color is no longer available"
        );
    }

    #[test]
    fn a_key_the_page_does_not_have_does_nothing() {
        let mut detail = sapphire_page().view;
        let (first, second) = (
            detail.variants[0].key.clone(),
            detail.variants[1].key.clone(),
        );
        assert_eq!(known_variant(&detail, &second), Some(&detail.variants[1]));
        assert_eq!(known_variant(&detail, "user.gone"), None);
        assert_eq!(known_variant(&detail, ""), None);
        assert!(is_own_color(&detail, &first));
        assert!(!is_own_color(&detail, &second));
        assert!(!is_own_color(&detail, "user.gone"));
        detail.variants[0].user = true;
        assert!(!is_own_color(&detail, &first));
    }

    #[test]
    fn a_late_answer_is_used_only_for_the_color_still_shown() {
        let asked = ("Sapphire", "user.a");
        assert!(still_the_choice(true, asked, Some(asked)));
        assert!(!still_the_choice(false, asked, Some(asked)));
        assert!(!still_the_choice(true, asked, Some(("Ruby", "user.a"))));
        assert!(!still_the_choice(true, asked, Some(("Sapphire", "user.b"))));
        assert!(!still_the_choice(true, asked, None));
    }

    #[test]
    fn the_design_takes_the_checked_color_once() {
        on_ui_thread(|| {
            crate::gui::window_local::release_all();
            let ui = MainWindow::new().expect("the window is built");
            let material = GemMaterial::by_name("Sapphire").unwrap();
            let fitting = built_in_variants("Sapphire")[1].clone();
            let calls = Rc::new(RefCell::new(0_usize));
            let answer = Rc::new(RefCell::new(ExplicitApply::Design));
            let (seen, given) = (Rc::clone(&calls), Rc::clone(&answer));
            install_variant_apply(move |_, _, _| {
                *seen.borrow_mut() += 1;
                *given.borrow()
            });
            ui.set_active_tab(commands::TAB_FILES);

            assert!(finish_choice(&ui, &material, None).unwrap());
            assert!(finish_choice(&ui, &material, Some(&fitting)).unwrap());
            assert_eq!(*calls.borrow(), 2);
            assert_eq!(ui.get_active_tab(), commands::TAB_3D);

            let mut trichroic = fitting;
            trichroic.absorption = AbsorptionTensor::biaxial(
                vec![AbsorptionBand::new(420.0, 40.0, 0.1)],
                vec![AbsorptionBand::new(480.0, 40.0, 0.2)],
                vec![AbsorptionBand::new(540.0, 40.0, 0.3)],
            );
            let problem = trichroic.validate_for(&material).unwrap_err().to_string();
            ui.set_active_tab(commands::TAB_FILES);
            assert_eq!(
                finish_choice(&ui, &material, Some(&trichroic))
                    .unwrap_err()
                    .to_string(),
                problem
            );
            assert_eq!(*calls.borrow(), 2);

            *answer.borrow_mut() = ExplicitApply::Busy;
            assert!(!finish_choice(&ui, &material, None).unwrap());
            crate::gui::window_local::release_all();
            assert!(!finish_choice(&ui, &material, None).unwrap());
            assert_eq!(ui.get_active_tab(), commands::TAB_FILES);
        });
    }
}
