//! The saved-color actions of the design color editor: "Save as Variant...", "Update" for a
//! snapshot of a saved variant that changed, and "Nearest Variant" for a legacy color.
//!
//! * **Save as Variant**: the editor's per-direction colors are saved as a variant of the
//!   design's material in the vault (`gui::optics::color_variant_store`), and the design then
//!   uses it as one undoable edit. A refusal (a blank name, a color the material does not
//!   accept, a vault failure) is shown as an error toast and nothing changes. The editor stays
//!   open and locked until the library has answered, and closes only on a stored color.
//! * **Update**: a design holds a snapshot of the saved variant it picked. When that variant
//!   was edited since, the Stone tab shows "Variant Changed" with an update action, which
//!   copies the stored color into the design (one undoable edit).
//! * **Nearest Variant**: a legacy single color on a pleochroic material can be replaced by
//!   the variant whose face-up color is closest to it (CIEDE2000). The material's own color
//!   is a candidate too.
//!
//! The name "Save as Variant..." starts with avoids the labels the material already has.
//!
//! The decisions are pure functions ([`nearest_entry`], [`nearest_selection`], [`update_of`],
//! [`persist`]), so they are unit-testable without a window. [`setup`] wires them to the Slint
//! callbacks. The library is reached over the vault desk (`gui::vault_desk`).

use crate::gui::messages::MessageKind;
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma::{
    color::body_color::{Illuminant, body_colors, delta_e_2000, lch_to_lab},
    optics::{
        absorption::{AbsorptionTensor, legacy_rgb_bands},
        materials::{
            AbsorptionUnit, GemMaterial,
            variants::{
                ColorVariant, MATERIAL_DEFAULT_LABEL, VariantProvenance, built_in_variants,
                face_up_swatch,
            },
        },
    },
};
use pleochroma_cut_core::{
    MaterialSelection,
    material::{VariantChoice, color::swatch_path_units},
};
use pleochroma_editor::{
    lch_color,
    material::{
        ColorEntry, legacy_color_on_pleochroic_host, listed_variants, selection_with_entry,
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;

use super::{ColorTicket, MaterialEdit, SharedAxes, lock_axes};

mod save;

use crate::{
    BodyColorEditorModel, EditorModel, MainWindow, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{self, Question},
        editor::{
            BUSY_EDIT_TEXT, body_color_combo::host_material, state::EditorState,
            view::refresh_body_colors,
        },
        optics::color_variant_store::{
            on_saved_variants_change, save_user_color_variant, suggested_label,
            user_color_variants,
        },
        show_toast, vault_desk,
    },
};
use save::{VariantPorts, save_design_variant, update_stale_variant};

/// The sentence for a missing vault (the main window registers it at start).
const NO_VAULT: &str = "The saved colors are not available right now.";

/// What "Nearest Variant" says when the design changed while the library was read.
const NEAREST_STALE: &str =
    "The color of this design changed meanwhile. Press Nearest Variant again.";

/// The oriented face-up D65 lab color of `tensor` (in `unit`) on `host` in a stone
/// `stone_width_mm` wide (`variants::face_up_swatch`, the color the combo chip shows).
fn face_up_lab(
    host: &GemMaterial,
    tensor: &AbsorptionTensor,
    unit: AbsorptionUnit,
    stone_width_mm: f64,
) -> [f64; 3] {
    face_up_swatch(tensor, unit, stone_width_mm, host).lab
}

/// The entry of `host` whose face-up color is closest (CIEDE2000) to `legacy_lab`, with its
/// label and its distance.
///
/// The candidates are the material's own color and `variants` (the combo's built-in and saved
/// variants, [`listed_variants`]). Each is seen face-up in a stone `stone_width_mm` wide, in
/// its own unit ([`face_up_lab`]), the same stone the legacy color is read for ([`legacy_lab`]).
fn nearest_entry(
    host: &GemMaterial,
    variants: &[ColorVariant],
    legacy_lab: [f64; 3],
    stone_width_mm: f64,
) -> (ColorEntry, String, f64) {
    let own = face_up_lab(host, &host.absorption, host.absorption_unit, stone_width_mm);
    let mut best = (
        ColorEntry::MaterialDefault,
        MATERIAL_DEFAULT_LABEL.to_owned(),
        delta_e_2000(legacy_lab, own),
    );
    for variant in variants {
        let lab = face_up_lab(host, &variant.absorption, variant.unit, stone_width_mm);
        let distance = delta_e_2000(legacy_lab, lab);
        if distance < best.2 {
            let entry = ColorEntry::Variant {
                key: variant.key.clone(),
            };
            best = (entry, variant.label.clone(), distance);
        }
    }
    best
}

/// The face-up lab color of the design's legacy color in a stone `stone_width_mm` wide. Band
/// rows (per millimetre) are read at the per-millimetre face-up path; a triple (per model unit)
/// at the width-scaled swatch path. `None` without a legacy color.
///
/// It is read for the same stone as the candidates of [`nearest_entry`], so the nearest
/// variant does not depend on the stone size by accident.
fn legacy_lab(material: &MaterialSelection, stone_width_mm: f64) -> Option<[f64; 3]> {
    let width = pleochroma::cast::f64_to_f32(stone_width_mm);
    let has_bands = material
        .body_color_bands_override
        .as_ref()
        .is_some_and(|rows| !rows.is_empty());
    if has_bands {
        return lch_color::lch_from_material(material, stone_width_mm).map(lch_to_lab);
    }
    let triple = material.body_color_override?;
    let tensor = AbsorptionTensor::isotropic(legacy_rgb_bands(triple));
    Some(
        body_colors(&tensor, swatch_path_units(width), Illuminant::D65)
            .unpolarised
            .lab,
    )
}

/// What "Update" finds in the design for the saved variant `stored`.
#[derive(Debug, Clone, PartialEq)]
enum Update {
    /// The design takes this selection, which holds the stored color.
    Copy(Box<MaterialSelection>),
    /// The design's copy already is the stored color (no undo step is added).
    Current,
    /// The design holds no variant, or one with another key.
    OtherColor,
}

/// What "Update" does to `material` with the stored color of `stored`.
fn update_of(material: &MaterialSelection, stored: &ColorVariant) -> Update {
    let held = material.color_variant_override.as_ref();
    if held.is_none_or(|held| held.key != stored.key) {
        return Update::OtherColor;
    }
    let next = material
        .clone()
        .with_color_variant(Some(VariantChoice::from_variant(stored)));
    if next == *material {
        Update::Current
    } else {
        Update::Copy(Box::new(next))
    }
}

/// Saves the editor's colors `choice` as a variant of `host` called `name` in `vault`. Returns
/// the choice a design stores for it: the new key, the trimmed name, the same tensor.
///
/// # Errors
///
/// The sentence to show the cutter: a blank name, a color the material does not accept, or a
/// vault failure.
fn persist(
    vault: &Database,
    host: &GemMaterial,
    name: &str,
    choice: &VariantChoice,
) -> Result<VariantChoice, String> {
    let label = name.trim().to_owned();
    let variant = ColorVariant {
        key: String::new(),
        label: label.clone(),
        material: host.name.clone(),
        absorption: choice.absorption.clone(),
        unit: choice.unit,
        reference_path_mm: choice.reference_path_mm,
        provenance: VariantProvenance::User,
    };
    let key = save_user_color_variant(vault, &variant).map_err(|error| error.to_string())?;
    Ok(VariantChoice {
        key,
        label,
        ..choice.clone()
    })
}

/// The design's selection, its host material and its stone width (mm). Or the sentence for why
/// they cannot be read now.
fn design_snapshot(
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> Result<(MaterialSelection, GemMaterial, f64), String> {
    let st = state.try_borrow().map_err(|_| BUSY_EDIT_TEXT.to_owned())?;
    let ctx = RenderContext::lock(render_ctx);
    let host = host_material(&st.design, &ctx.custom_materials).map(Cow::into_owned);
    drop(ctx);
    let host = host.ok_or_else(|| "This design's material could not be resolved.".to_owned())?;
    let width = lch_color::stone_width_mm(st.design.girdle_diameter_mm);
    Ok((st.design.material.clone(), host, width))
}

/// The labels the host's variants already carry: the built-in ones and those of `saved`.
fn taken_labels(host_name: &str, saved: &[ColorVariant]) -> Vec<String> {
    built_in_variants(host_name)
        .into_iter()
        .chain(saved.iter().cloned())
        .map(|variant| variant.label)
        .collect()
}

/// Opens the name row on a name that no variant of `host_name` carries. Without the saved list
/// only the built-in labels are avoided; the library refuses a taken name when it is saved.
fn land_suggestion(
    ui: &MainWindow,
    families: &[&'static str],
    host_name: &str,
    saved: Result<Vec<ColorVariant>, String>,
) {
    let taken = taken_labels(host_name, &saved.unwrap_or_default());
    let model = ui.global::<BodyColorEditorModel>();
    // The field selects its text when it appears, so the name is set first.
    model.set_variant_name(suggested_label(families, &taken).into());
    model.set_naming(true);
}

/// "Save as Variant...": reads the saved variants of the design's material, then opens the name
/// row. The suggestion starts from the coarse color of the first direction.
fn suggest_name(ui: &MainWindow, ports: &VariantPorts) {
    let families: Vec<&'static str> = lock_axes(&ports.axes)
        .lch
        .iter()
        .filter_map(|row| lch_color::color_family(*row))
        .collect();
    let host_name = match design_snapshot(&ports.state, &ports.render_ctx) {
        Ok((_, host, _)) => host.name,
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            return;
        }
    };
    let wanted = host_name.clone();
    vault_desk::read(
        ui,
        ports.naming.ask(),
        move |vault| {
            vault.read(|db| user_color_variants(db, &wanted).map_err(|error| format!("{error:#}")))
        },
        move |ui: &MainWindow, answer| {
            let saved = background::settled(answer, "The saved colors could not be read");
            land_suggestion(ui, &families, &host_name, saved);
        },
    );
}

/// What the read of "Nearest Variant" found.
struct Nearest {
    /// The closest candidate.
    entry: ColorEntry,
    /// Its label.
    label: String,
    /// The variants it was chosen from.
    variants: Vec<ColorVariant>,
}

/// The candidate of `host` closest to `lab` in a stone `width_mm` wide, from the saved variants
/// of `db`. Runs on the desk's reader.
///
/// # Errors
///
/// The saved colors could not be read.
fn read_nearest(
    db: &Database,
    host: &GemMaterial,
    lab: [f64; 3],
    width_mm: f64,
) -> Result<Nearest, String> {
    let saved = user_color_variants(db, &host.name)
        .map_err(|error| format!("The saved colors could not be read: {error:#}"))?;
    let variants = listed_variants(host, &saved);
    let (entry, label, _) = nearest_entry(host, &variants, lab, width_mm);
    Ok(Nearest {
        entry,
        label,
        variants,
    })
}

/// The selection `found` gives the design's `current` one, which must still be the one the
/// question was asked for.
fn nearest_selection(
    current: &MaterialSelection,
    asked_for: &MaterialSelection,
    found: &Nearest,
) -> Result<MaterialSelection, &'static str> {
    if current != asked_for {
        return Err(NEAREST_STALE);
    }
    Ok(selection_with_entry(
        current.clone(),
        &found.entry,
        current,
        &found.variants,
    ))
}

/// Uses `found` on the design as one undoable edit, when the design is still the stone `bound`
/// and holds the selection `asked_for`. Returns the label of the variant.
fn apply_nearest(
    ports: &VariantPorts,
    asked_for: &MaterialSelection,
    bound: &ColorTicket,
    found: Result<Nearest, String>,
) -> Result<String, String> {
    let found = found?;
    let now = ColorTicket::now(&ports.state, &ports.render_ctx)?;
    if bound.refusal(&now).is_some() {
        return Err(NEAREST_STALE.to_owned());
    }
    let refused = Cell::new(None);
    (ports.edit)(&|current| match nearest_selection(current, asked_for, &found) {
        Ok(next) => Some(next),
        Err(sentence) => {
            refused.set(Some(sentence));
            None
        }
    })?;
    match refused.get() {
        Some(sentence) => Err(sentence.to_owned()),
        None => Ok(found.label),
    }
}

/// Applies the answer of "Nearest Variant" and says what it came to.
fn land_nearest(
    ui: &MainWindow,
    ports: &VariantPorts,
    asked_for: &MaterialSelection,
    bound: &ColorTicket,
    found: Result<Nearest, String>,
) {
    match apply_nearest(ports, asked_for, bound, found) {
        Ok(label) => show_toast(
            ui,
            &format!("This design now uses the color variant '{label}'."),
            MessageKind::Success,
        ),
        Err(message) => show_toast(ui, &message, MessageKind::Error),
    }
}

/// "Nearest Variant": checks what needs no library, then reads the saved variants over the vault
/// desk; [`land_nearest`] replaces the legacy color of the design.
///
/// # Errors
///
/// The sentence for a refusal that needs no library.
fn request_nearest(ui: &MainWindow, ports: &Rc<VariantPorts>) -> Result<(), String> {
    let (material, host, width) = design_snapshot(&ports.state, &ports.render_ctx)?;
    if !legacy_color_on_pleochroic_host(&material, &host) {
        return Err("This design has no single legacy color to replace.".to_owned());
    }
    let lab = legacy_lab(&material, width)
        .ok_or_else(|| "The legacy color of this design could not be read.".to_owned())?;
    let bound = ColorTicket::now(&ports.state, &ports.render_ctx)?;
    let done_ports = Rc::clone(ports);
    vault_desk::read(
        ui,
        ports.nearest.ask(),
        move |vault| vault.read(|db| read_nearest(db, &host, lab, width)),
        move |ui: &MainWindow, answer| {
            let found = background::settled(answer, "The nearest variant could not be found");
            land_nearest(ui, &done_ports, &material, &bound, found);
        },
    );
    Ok(())
}

/// Refreshes what shows a saved list: the Stone tab, the toolbar and the Material Reference.
/// While the design is being edited the next panel refresh shows the list.
fn show_landed_list(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    let Ok(st) = state.try_borrow() else {
        return;
    };
    if st.has_design {
        refresh_body_colors(ui, render_ctx, &st);
    }
    drop(st);
    ui.global::<ViewportModel>().invoke_render_color_refresh();
    crate::gui::material_reference::materials_changed();
}

/// Registers "Save as Variant...", the suggested name, "Update" and "Nearest Variant".
pub(super) fn setup(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    edit: &MaterialEdit,
    axes: &SharedAxes,
    opening: Question,
    naming: Question,
) {
    let editor = ui.global::<BodyColorEditorModel>();

    // A list that lands after the first look shows without another edit.
    let (list_state, list_ctx) = (Rc::clone(state), Arc::clone(render_ctx));
    on_saved_variants_change(move |ui, _| show_landed_list(ui, &list_state, &list_ctx));

    // The library is reached over the vault desk, never in these callbacks: a callback checks
    // what needs no library and returns. The read or write runs on the desk's threads, and
    // its landing changes the design and says what came of it.
    let ports = Rc::new(VariantPorts {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        edit: Rc::clone(edit),
        axes: Arc::clone(axes),
        update: Question::default(),
        opening,
        naming,
        nearest: Question::default(),
    });
    let (ports_name, weak) = (Rc::clone(&ports), ui.as_weak());
    editor.on_suggest_variant_name(move || {
        if let Some(ui) = weak.upgrade() {
            suggest_name(&ui, &ports_name);
        }
    });

    let (ports_save, weak) = (Rc::clone(&ports), ui.as_weak());
    editor.on_save_variant_requested(move |name| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if let Err(message) = save_design_variant(&ui, &ports_save, name.as_str()) {
            show_toast(&ui, &message, MessageKind::Error);
        }
    });

    let (ports_update, weak) = (Rc::clone(&ports), ui.as_weak());
    ui.global::<EditorModel>()
        .on_update_body_color_variant(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            if let Err(message) = update_stale_variant(&ui, &ports_update) {
                show_toast(&ui, &message, MessageKind::Error);
            }
        });

    let (ports_near, weak) = (Rc::clone(&ports), ui.as_weak());
    ui.global::<EditorModel>()
        .on_convert_to_nearest_variant(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            if let Err(message) = request_nearest(&ui, &ports_near) {
                show_toast(&ui, &message, MessageKind::Error);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::optics::color_variant_store::{BLANK_NAME, load_user_color_variant};
    use pleochroma::optics::absorption::AbsorptionBand;
    use pleochroma_cut_core::material::{CUSTOM_VARIANT_KEY, CUSTOM_VARIANT_LABEL};

    mod reads;

    fn sapphire() -> MaterialSelection {
        MaterialSelection {
            name: Some("Sapphire".to_owned()),
            ..MaterialSelection::none()
        }
    }

    #[test]
    fn a_landed_list_waits_while_the_design_is_being_edited() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let state = Rc::new(RefCell::new(EditorState::fresh()));
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            let held = state.borrow_mut();
            show_landed_list(&ui, &state, &ctx);
            drop(held);
            show_landed_list(&ui, &state, &ctx);
            crate::gui::window_local::release_all();
        });
    }

    /// A pleochroic uniaxial tensor with one energy band per ray of the given peaks.
    fn tensor(o_peak: f32, e_peak: f32) -> AbsorptionTensor {
        AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(540.0, 3000.0, o_peak)],
            vec![AbsorptionBand::energy(450.0, 3000.0, e_peak)],
        )
    }

    fn saved(key: &str, label: &str, o_peak: f32, e_peak: f32) -> ColorVariant {
        ColorVariant {
            key: key.to_owned(),
            label: label.to_owned(),
            material: "Sapphire".to_owned(),
            absorption: tensor(o_peak, e_peak),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 7.0,
            provenance: VariantProvenance::User,
        }
    }

    fn custom_choice(absorption: AbsorptionTensor) -> VariantChoice {
        VariantChoice {
            key: CUSTOM_VARIANT_KEY.to_owned(),
            label: CUSTOM_VARIANT_LABEL.to_owned(),
            absorption,
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 7.0,
        }
    }

    fn memory_vault() -> Database {
        Database::new(Some(":memory:")).expect("in-memory vault")
    }

    #[test]
    fn the_nearest_entry_is_the_variant_whose_face_up_color_is_closest() {
        let host = GemMaterial::sapphire();
        let dark = saved("user.dark", "Dark", 3.0, 3.0);
        let pale = saved("user.pale", "Pale", 0.05, 0.05);
        let variants = [dark.clone(), pale.clone()];
        // A legacy color that is exactly the pale variant's face-up color picks it.
        let lab = face_up_lab(&host, &pale.absorption, pale.unit, 7.0);
        let (entry, label, distance) = nearest_entry(&host, &variants, lab, 7.0);
        assert_eq!(
            entry,
            ColorEntry::Variant {
                key: "user.pale".to_owned()
            }
        );
        assert_eq!(label, "Pale");
        assert!(distance < 1e-9, "{distance}");
        // Exactly the dark one's color picks the dark one.
        let lab = face_up_lab(&host, &dark.absorption, dark.unit, 7.0);
        let (entry, _, _) = nearest_entry(&host, &variants, lab, 7.0);
        assert_eq!(
            entry,
            ColorEntry::Variant {
                key: "user.dark".to_owned()
            }
        );
    }

    #[test]
    fn the_materials_own_color_is_a_candidate_and_wins_for_its_own_face_up_color() {
        let host = GemMaterial::sapphire();
        let variants = [saved("user.dark", "Dark", 3.0, 3.0)];
        let lab = face_up_lab(&host, &host.absorption, host.absorption_unit, 7.0);
        let (entry, label, _) = nearest_entry(&host, &variants, lab, 7.0);
        assert_eq!(entry, ColorEntry::MaterialDefault);
        assert_eq!(label, "Material Default");
        // With no variants at all the material's own color is the only choice.
        let (only, _, _) = nearest_entry(&host, &[], [50.0, 0.0, 0.0], 7.0);
        assert_eq!(only, ColorEntry::MaterialDefault);
    }

    #[test]
    fn a_legacy_triple_and_bands_have_a_lab_color_and_no_color_has_none() {
        assert!(legacy_lab(&sapphire(), 7.0).is_none());
        let triple = sapphire().with_body_color(Some([0.2, 0.4, 2.8]));
        assert!(legacy_lab(&triple, 7.0).is_some());
        let banded = sapphire().with_body_color_bands(
            Some([0.2, 0.4, 2.8]),
            Some(vec![[460.0, 2500.0, 0.25]]),
            None,
        );
        assert!(legacy_lab(&banded, 7.0).is_some());
    }

    /// The legacy color and the candidates are read for the same stone, so a wider stone darkens
    /// the legacy color as it darkens the candidates.
    #[test]
    fn the_legacy_color_is_read_for_the_stone_width_of_the_candidates() {
        let triple = sapphire().with_body_color(Some([0.2, 0.4, 2.8]));
        let at = |width| legacy_lab(&triple, width).expect("a legacy color")[0];
        assert!(at(14.0) < at(7.0), "a wider stone is darker");
        let banded = sapphire().with_body_color_bands(
            Some([0.2, 0.4, 2.8]),
            Some(vec![[460.0, 2500.0, 0.25]]),
            None,
        );
        let at = |width| legacy_lab(&banded, width).expect("a legacy color")[0];
        assert!(at(14.0) < at(7.0), "so is the band form");
        // The candidates follow the width too.
        let host = GemMaterial::sapphire();
        let dark = saved("user.dark", "Dark", 3.0, 3.0);
        let wide = face_up_lab(&host, &dark.absorption, dark.unit, 14.0);
        let narrow = face_up_lab(&host, &dark.absorption, dark.unit, 7.0);
        assert!(wide[0] <= narrow[0]);
    }

    /// The conversion keeps the pleochroism: applying the nearest entry gives a design with a
    /// variant (or the material's own color) and no legacy color left.
    #[test]
    fn applying_the_nearest_entry_replaces_the_legacy_color() {
        let host = GemMaterial::sapphire();
        let variant = saved("user.pale", "Pale", 0.05, 0.05);
        let legacy = sapphire().with_body_color(Some([0.2, 0.4, 2.8]));
        assert!(legacy_color_on_pleochroic_host(&legacy, &host));
        let lab = face_up_lab(&host, &variant.absorption, variant.unit, 7.0);
        let (entry, _, _) = nearest_entry(&host, std::slice::from_ref(&variant), lab, 7.0);
        let next = selection_with_entry(legacy.clone(), &entry, &legacy, &[variant]);
        assert_eq!(next.body_color_override, None);
        assert_eq!(
            next.color_variant_override.as_ref().map(|c| c.key.as_str()),
            Some("user.pale")
        );
        assert!(!legacy_color_on_pleochroic_host(&next, &host));
        // An isotropic host never has the legacy note, so the action is refused there.
        assert!(!legacy_color_on_pleochroic_host(
            &legacy,
            &GemMaterial::diamond()
        ));
    }

    /// The selection "Update" would give `material`.
    fn copied(material: &MaterialSelection, stored: &ColorVariant) -> MaterialSelection {
        match update_of(material, stored) {
            Update::Copy(next) => *next,
            other => panic!("expected a copy, got {other:?}"),
        }
    }

    #[test]
    fn an_update_tells_a_copy_from_nothing_to_do() {
        let before = saved("user.1", "Mine", 0.6, 0.3);
        let design = sapphire().with_color_variant(Some(VariantChoice::from_variant(&before)));
        // Current: nothing to update.
        assert_eq!(update_of(&design, &before), Update::Current);
        let edited = saved("user.1", "Mine", 1.5, 0.3);
        let next = copied(&design, &edited);
        assert_eq!(
            next.color_variant_override.as_ref().map(|c| &c.absorption),
            Some(&edited.absorption)
        );
        assert_eq!(next.name, design.name, "nothing but the color changes");
        // A rename alone (same tensor) refreshes the label the design shows.
        let mut renamed = before.clone();
        renamed.label = "Deeper".to_owned();
        let next = copied(&design, &renamed);
        assert_eq!(
            next.color_variant_override
                .as_ref()
                .map(|c| c.label.as_str()),
            Some("Deeper")
        );
        // Another variant's key, or no variant, is never touched.
        let other = saved("user.2", "Other", 1.5, 0.3);
        assert_eq!(update_of(&design, &other), Update::OtherColor);
        assert_eq!(update_of(&sapphire(), &before), Update::OtherColor);
    }

    #[test]
    fn a_saved_variant_becomes_a_choice_with_its_new_key_and_the_trimmed_name() {
        let vault = memory_vault();
        let host = GemMaterial::sapphire();
        let choice = custom_choice(tensor(0.6, 0.3));
        let chosen = persist(&vault, &host, "  Dusk Rose  ", &choice).expect("saved");
        assert!(chosen.key.starts_with("user."));
        assert_eq!(chosen.label, "Dusk Rose");
        assert_eq!(chosen.absorption, choice.absorption);
        assert_eq!(chosen.unit, choice.unit);
        assert_eq!(
            chosen.reference_path_mm, choice.reference_path_mm,
            "the saved variant keeps the stone width the colors were solved for"
        );
        // It is stored under that key, for the host's material, and the design can use it.
        let stored = load_user_color_variant(&vault, &chosen.key)
            .expect("read")
            .expect("stored");
        assert_eq!(stored.material, "Sapphire");
        assert_eq!(stored.label, "Dusk Rose");
        let design =
            lch_color::recoloured_with_choice(&sapphire(), chosen.clone()).expect("a change");
        assert_eq!(design.color_variant_override, Some(chosen));
        assert!(!variant_is_stale_for_test(&design, &stored));
        // A second save of the same colors is another variant, not the first one replaced.
        let again = persist(&vault, &host, "Another", &choice).expect("saved");
        assert_ne!(again.key, design.color_variant_override.unwrap().key);
    }

    /// Whether `stored` differs from the design's snapshot (the combo's stale rule).
    fn variant_is_stale_for_test(design: &MaterialSelection, stored: &ColorVariant) -> bool {
        matches!(update_of(design, stored), Update::Copy(_))
    }

    #[test]
    fn the_refusals_of_the_store_reach_the_cutter_as_sentences() {
        let vault = memory_vault();
        let host = GemMaterial::sapphire();
        let blank = persist(&vault, &host, "   ", &custom_choice(tensor(0.6, 0.3)))
            .expect_err("a blank name");
        assert_eq!(blank, BLANK_NAME);
        // A single color for a pleochroic host does not fit it.
        let flat = custom_choice(AbsorptionTensor::isotropic(vec![AbsorptionBand::energy(
            540.0, 3000.0, 0.6,
        )]));
        let refused = persist(&vault, &host, "Flat", &flat).expect_err("a rank mismatch");
        assert!(refused.contains("does not fit Sapphire"), "{refused}");
    }

    #[test]
    fn the_suggested_name_avoids_the_labels_the_material_already_has() {
        let mine = saved("user.1", "Harness Mine", 0.6, 0.3);
        let taken = taken_labels("Sapphire", &[mine]);
        assert!(taken.iter().any(|label| label == "Harness Mine"));
        assert!(taken.iter().any(|label| label == "Material Default"));
        assert_eq!(taken_labels("No Such Material", &[]), [] as [String; 0]);
    }
}
