//! The window's buttons that act on the rest of the app: Preview As, Edit Material, Duplicate as
//! Custom and Use for Design. Each one goes through the path the Stone tab and the Material Editor already
//! use, so undo, the preview badge and the toasts behave exactly as they do there.

use crate::{
    EditorModel, MainWindow, ViewportModel,
    gui::{
        commands,
        optics::crystal_optics::{crystal_system_to_index, optical_character_to_index},
        render::material::{ExplicitApply, apply_explicit_material},
        show_toast,
    },
};
use pleochroma::optics::materials::{GemMaterial, OpticalCharacter};
use pleochroma_cut_core::material::built_in_material_by_exact_name;
use pleochroma_editor::material_reference::MaterialDetail;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

/// Whether an editable design is open on the viewport: the only case in which Use for Design
/// can change anything.
#[must_use]
pub(super) fn design_is_open(ui: &MainWindow) -> bool {
    ui.global::<EditorModel>().get_has_design()
        && ui.global::<ViewportModel>().get_shows_editor_design()
}

/// The stone width of the open design in millimeters, 0 when no design is open or its girdle
/// diameter is not a plain positive number.
#[must_use]
pub(super) fn design_width_mm(ui: &MainWindow) -> f64 {
    if !design_is_open(ui) {
        return 0.0;
    }
    ui.global::<EditorModel>()
        .get_girdle_diameter_mm()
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

/// The entries of the Material Editor's Load Preset Template picker that start from a built-in
/// material of the same name (the picker's "Custom" entry starts from nothing).
const EDITOR_TEMPLATES: [&str; 11] = [
    "Cubic Zirconia",
    "Diamond",
    "Emerald",
    "Quartz",
    "Ruby",
    "Sapphire",
    "Spinel",
    "Synthetic Moissanite",
    "Tanzanite",
    "Topaz",
    "Zircon",
];

/// The Load Preset Template entry that starts from the material `name`, if the picker has one.
#[must_use]
fn editor_template_for(name: &str) -> Option<&'static str> {
    EDITOR_TEMPLATES
        .iter()
        .copied()
        .find(|template| template.eq_ignore_ascii_case(name.trim()))
}

/// The three starts "Duplicate as Custom..." takes, by what the material is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DuplicateCase {
    /// One of the eleven Load Preset Template entries, named here: the editor loads it as if it
    /// had been picked.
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
    }
}

/// Fills `ViewportModel.selected_custom_material_*` with the Simple optics of the built-in
/// material `name`, when the pre-fill found no saved material of that name. A color is not
/// copied: the editor opens on "Clear".
///
/// Called by `ViewportModel.material_editor_prefill_for` after the saved row was looked for.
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
    viewport.set_selected_custom_material_specific_gravity(0.0);
    viewport.set_selected_custom_material_crystal_system_idx(optics.crystal_system_idx);
    viewport.set_selected_custom_material_optical_character_idx(optics.optical_character_idx);
    viewport.set_selected_custom_material_biaxial_delta_beta_alpha(optics.biaxial_delta_beta_alpha);
    viewport.set_selected_custom_material_color_idx(0);
    viewport.set_selected_custom_material_rgb(ModelRc::new(VecModel::from(vec![0.0_f32; 3])));
    viewport.set_selected_custom_material_color_recipe_json(SharedString::default());
}

/// Opens the Material Editor on the material `source` instead of the design's: its values are
/// pushed first (the editor's sections read their state as they are built), then the editor
/// opens in the main window, which is brought forward. `new_name` is the name of a new material
/// ("" for none); `as_copy` marks the values as a copy of a saved material.
fn open_editor_on(ui: &MainWindow, source: &str, new_name: &str, as_copy: bool) {
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_material_editor_prefill_for(source.into());
    viewport.set_material_editor_template(SharedString::default());
    viewport.set_material_editor_edit_name(source.into());
    viewport.set_material_editor_as_copy(as_copy);
    viewport.set_material_editor_new_name(new_name.into());
    viewport.set_material_editor_open(true);
    super::show_main_window(ui);
}

/// Whether the Material Editor is already open; if so the cutter is told to close it first.
fn editor_is_busy(ui: &MainWindow) -> bool {
    let busy = ui.global::<ViewportModel>().get_material_editor_open();
    if busy {
        super::show_main_window(ui);
        show_toast(
            ui,
            "The Material Editor is already open. Close it first.",
            "info",
        );
    }
    busy
}

/// "Edit Material...": opens the Material Editor on the custom material `custom_name` (the
/// stored spelling), whichever material the open design uses. `None` is a material that is not
/// the user's own, which the buttons never offer.
pub(super) fn edit_material(ui: &MainWindow, custom_name: Option<&str>) {
    let Some(name) = custom_name else {
        show_toast(
            ui,
            "Only your own materials can be edited. Use Duplicate as Custom... for this one.",
            "info",
        );
        return;
    };
    if !editor_is_busy(ui) {
        open_editor_on(ui, name, "", false);
    }
}

/// "Duplicate as Custom...": a Load Preset Template material loads its entry as if it had been
/// picked; any other built-in opens the editor on its Simple optics under "Custom <Name>"; a
/// custom material (`custom_name`, the stored spelling) opens on itself as "<Name> Copy".
pub(super) fn duplicate_as_custom(ui: &MainWindow, name: &str, custom_name: Option<&str>) {
    let case = duplicate_case(name, custom_name.is_some());
    if case == DuplicateCase::Unknown {
        show_toast(ui, &format!("{name} is no longer a material."), "info");
        return;
    }
    if editor_is_busy(ui) {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    match case {
        DuplicateCase::Template(template) => {
            viewport.set_material_editor_edit_name(SharedString::default());
            viewport.set_material_editor_as_copy(false);
            viewport.set_material_editor_new_name(SharedString::default());
            viewport.set_material_editor_template(template.into());
            viewport.set_material_editor_open(true);
            super::show_main_window(ui);
        }
        DuplicateCase::BuiltIn => {
            open_editor_on(ui, name.trim(), &built_in_start_name(name.trim()), false);
            show_toast(
                ui,
                &format!(
                    "Started from {name}: index, dispersion, birefringence and crystal data. Its exact index curve and its color are not copied."
                ),
                "info",
            );
        }
        DuplicateCase::Custom => {
            let source = custom_name.unwrap_or(name);
            open_editor_on(ui, source, &copy_name(source), true);
        }
        DuplicateCase::Unknown => {}
    }
}

/// The row of the Stone tab's color list that shows `label`, compared without regard to case.
fn color_row_of(options: &ModelRc<SharedString>, label: &str) -> Option<i32> {
    options
        .iter()
        .position(|option| option.as_str().eq_ignore_ascii_case(label))
        .and_then(|index| i32::try_from(index).ok())
}

/// "Use for Design": sets the open design's color to variant `index` of `detail`, the same way
/// a tile of the Stone tab's color list does (`EditorModel.apply_design_material`, one undo
/// step). When the design is made of another material, that material is chosen first.
///
/// Once the color is applied the Design place is brought forward, like [`preview_as`]: the stone
/// that changed is shown there. A refusal (toasted) leaves the main window as it is.
pub(super) fn use_variant(ui: &MainWindow, detail: &MaterialDetail, index: usize) {
    if !design_is_open(ui) {
        show_toast(ui, "Open a design to use this color for it.", "info");
        return;
    }
    let Some(variant) = detail.variants.get(index) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let same_material = viewport
        .get_design_material_name()
        .as_str()
        .eq_ignore_ascii_case(&detail.name);
    if !same_material && apply_explicit_material(ui, &detail.name, None) == ExplicitApply::Busy {
        return;
    }
    let editor = ui.global::<EditorModel>();
    // Row 0 is the material's own color; the variants follow under their labels.
    let row = if index == 0 {
        Some(0)
    } else {
        color_row_of(&editor.get_body_color_options(), &variant.label)
    };
    let Some(row) = row else {
        show_toast(
            ui,
            "This color is not offered for the design's material.",
            "info",
        );
        return;
    };
    editor.set_body_color_index(row);
    editor.invoke_apply_design_material(
        editor.get_material_combo_index(),
        editor.get_ri_override_text(),
        row,
    );
    commands::show_tab(ui, commands::TAB_3D);
}
