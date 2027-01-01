//! The material editor's "Color Variants" section: the named colors of one material.
//!
//! The list shows the variants that ship with the program (read-only, with the first source line
//! and an "Estimated" mark when the numbers are an estimate) and the ones the cutter saved
//! ([`super::color_variant_store`]): those can be renamed and deleted. "Duplicate" saves an
//! editable per-millimeter copy of any row, so a built-in color becomes the cutter's own to rename
//! and delete. A design that picked a variant keeps its own copy of the color, so none of this
//! changes a design. Each row's chip is the oriented face-up color of the variant
//! (`variants::face_up_swatch`) for the stone width it is calibrated for; its tooltip names the
//! color of each direction.
//!
//! The rows are built by pure functions ([`rows_for`], [`copy_of`]) so the rules are unit-testable
//! without a window; [`setup`] wires them to `ColorVariantsModel`. The library is read and
//! written on the vault desk; the built-in rows are there at once. A read that fails is said in
//! the note; "nothing saved" is said only after a read that found nothing.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma::render_setup::find_material;
use pleochroma::{
    color::body_color::{BodyColor, BodyColors, Illuminant, body_colors},
    optics::materials::{
        AbsorptionUnit, GemMaterial,
        variants::{
            ColorVariant, MATERIAL_DEFAULT_REFERENCE_PATH_MM, VariantProvenance, built_in_variants,
            face_up_swatch, face_up_swatch_path, tensor_rank,
        },
    },
};
use pleochroma_cut_core::material::pattern::per_mm_rows;
use pleochroma_editor::lch_color::{axis_rows, color_family, lch_of_body_color};
use pleochroma_vault::db::sqlite::{ColorVariantListing, Database};
use slint::{ComponentHandle, SharedString};

use super::color_variant_store::{
    VariantEdit, edit_user_color_variant_if_current, estimated_note, save_user_color_variant,
    saved_variants_changed, unique_label,
};
use crate::{
    ColorVariantRow, ColorVariantsModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        background::{self, Question},
        model_sync::{set_options, sync_rows},
        show_toast, vault_desk,
    },
};

mod targets;

use targets::{Target, Targets};

/// The sentence when the prompt's displayed target no longer matches the library.
const STALE_TARGET: &str =
    "This variant was changed or deleted meanwhile. Close the question and choose it again.";

/// The start of the sentence for a list that could not be read.
const UNREAD: &str = "The saved variants could not be read";

/// One row of the list, as plain values.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    /// The variant behind the row.
    variant: ColorVariant,
    /// Where the color comes from.
    detail: String,
    /// The face-up color, sRGB bytes.
    swatch: [u8; 3],
    /// Saved by the cutter (rename and delete are offered).
    saved: bool,
    /// An estimated built-in variant.
    estimated: bool,
    /// The tooltip: the color of each direction and the estimate note.
    tip: String,
}

/// The color of each direction of `variant` as a sentence: "Along the Axis: Blue / Across the
/// Axis: Green" for a pleochroic one, "Face-up color: Blue." otherwise. A direction whose
/// color has no finite `[L*, C*, h]` is called "Unknown".
fn directions_line(variant: &ColorVariant, colors: &BodyColors) -> String {
    let tensor = &variant.absorption;
    if !tensor.pleochroic() {
        return format!(
            "Face-up color: {}.",
            color_family(lch_of_body_color(&colors.unpolarised)).unwrap_or("Unknown")
        );
    }
    let mut rays: Vec<&BodyColor> = vec![&colors.o_ray];
    if let Some(beta) = &colors.beta_ray {
        rays.push(beta);
    }
    rays.push(&colors.e_ray);
    axis_rows(tensor_rank(tensor))
        .iter()
        .zip(rays)
        .map(|(row, color)| {
            format!(
                "{}: {}",
                row.label,
                color_family(lch_of_body_color(color)).unwrap_or("Unknown")
            )
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

/// The list line under a variant's name.
fn detail_of(provenance: &VariantProvenance) -> String {
    match provenance {
        VariantProvenance::MaterialDefault => "The material's own color".to_owned(),
        VariantProvenance::User => "Saved by you".to_owned(),
        VariantProvenance::BuiltIn { sources, .. } => sources
            .iter()
            .flat_map(|source| source.lines())
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map_or_else(|| "Built in".to_owned(), str::to_owned),
    }
}

/// The row of `variant` on `host`.
///
/// The chip is the oriented face-up color for the stone width the variant is calibrated for (its
/// `reference_path_mm`, in the variant's own unit; 7 mm is the stone width, not the path); the
/// tooltip names the color of each direction at the same path.
fn row_of(host: &GemMaterial, variant: &ColorVariant) -> Row {
    let swatch = face_up_swatch(
        &variant.absorption,
        variant.unit,
        f64::from(variant.reference_path_mm),
        host,
    );
    let colors = body_colors(
        &variant.absorption,
        face_up_swatch_path(variant.unit, variant.reference_path_mm),
        Illuminant::D65,
    );
    let note = estimated_note(&variant.provenance);
    let mut tip = directions_line(variant, &colors);
    if let Some(note) = &note {
        tip.push(' ');
        tip.push_str(note);
    }
    Row {
        detail: detail_of(&variant.provenance),
        swatch: swatch.srgb,
        saved: variant.provenance == VariantProvenance::User,
        estimated: note.is_some(),
        tip,
        variant: variant.clone(),
    }
}

/// The rows of the material `host`: its built-in variants (the Material Default first, then the
/// data file's in file order), then the cutter's saved ones. A saved variant is listed even when
/// the material rejects it, so it can always be renamed or deleted.
fn rows_for(host: &GemMaterial, saved: &[ColorVariant]) -> Vec<Row> {
    built_in_variants(&host.name)
        .iter()
        .chain(
            saved
                .iter()
                .filter(|variant| variant.material.eq_ignore_ascii_case(&host.name)),
        )
        .map(|variant| row_of(host, variant))
        .collect()
}

/// An editable saved copy of `variant`: no key yet (the store makes one), a "<label> Copy" name
/// that is unique among `taken`, provenance of the cutter's own.
///
/// Every saved variant is per millimeter: a per-model-unit source (a Material Default) is
/// converted with the render's own factor (`pattern::per_mm_rows`), and the copy is calibrated for
/// the 7 mm stone those numbers are tuned to. A per-millimeter source keeps its tensor and its
/// width bit for bit. The store accepts the copy of every shipped row:
/// `ColorVariant::validate_for` accepts a shipped band wherever it is found.
fn copy_of(variant: &ColorVariant, taken: &[String]) -> ColorVariant {
    let reference_path_mm = match variant.unit {
        AbsorptionUnit::ModelUnit => MATERIAL_DEFAULT_REFERENCE_PATH_MM,
        AbsorptionUnit::PerMm => variant.reference_path_mm,
    };
    ColorVariant {
        key: String::new(),
        label: unique_label(&format!("{} Copy", variant.label), taken),
        absorption: per_mm_rows(variant).to_tensor(),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm,
        provenance: VariantProvenance::User,
        ..variant.clone()
    }
}

/// The materials whose variants can be managed, in list order: the custom materials, then the
/// built-in ones.
fn material_names(custom: &[GemMaterial]) -> Vec<String> {
    custom
        .iter()
        .chain(GemMaterial::built_in())
        .map(|material| material.name.clone())
        .collect()
}

/// The position of `wanted` in `names` (ASCII case ignored), the first entry when it is not there.
fn index_of(names: &[String], wanted: &str) -> usize {
    names
        .iter()
        .position(|name| name.eq_ignore_ascii_case(wanted.trim()))
        .unwrap_or(0)
}

/// The material called `name` among `custom` and the built-in ones (a one-color stand-in when it
/// is none of them, which only the chips of its rows need).
fn host_of(name: &str, custom: &[GemMaterial]) -> GemMaterial {
    find_material(custom, name)
        .cloned()
        .unwrap_or_else(|| GemMaterial::new_custom(name, 1.5, 0.0, 0.0, [0.0; 3]))
}

/// What is known about the saved variants of the listed material.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Listing {
    /// The read is under way.
    #[default]
    Reading,
    /// The read answered; `unreadable` rows of the material are not listed.
    Read {
        /// The rows this version cannot read.
        unreadable: usize,
    },
    /// The read failed, with the sentence to show.
    Failed(String),
}

/// What one window's section lists now.
#[derive(Default)]
struct Shown {
    /// The materials in the combo.
    materials: Vec<String>,
    /// The custom materials of the render context when the section was opened.
    custom: Arc<Vec<GemMaterial>>,
    /// The material whose variants are listed, using its vault name as the key.
    material: String,
    /// The saved variants last read from this window's library.
    saved: Vec<ColorVariant>,
    /// Whether `saved` is read, under way or unreadable.
    listing: Listing,
    /// The exact revisions of the saved variants that were shown.
    targets: Targets,
}

impl Shown {
    fn select_material(&mut self, material: String) {
        self.material = material;
        self.saved.clear();
        self.targets.clear();
        self.listing = Listing::Reading;
    }

    /// Takes the answer of a read. A failed one keeps the rows.
    fn land(&mut self, answer: Result<ColorVariantListing, String>) {
        match answer {
            Ok(found) => {
                let (saved, undecoded) = self.targets.refresh(found.rows);
                self.saved = saved;
                self.listing = Listing::Read {
                    unreadable: found.damaged + undecoded,
                };
            }
            Err(sentence) => self.listing = Listing::Failed(sentence),
        }
    }

    /// [`Self::land`] for a read of `material`: nothing changes when another material is listed.
    fn land_for(&mut self, material: &str, answer: Result<ColorVariantListing, String>) -> bool {
        let listed = self.material.eq_ignore_ascii_case(material);
        if listed {
            self.land(answer);
        }
        listed
    }
}

/// Each callback owns the window's section state.
#[derive(Default)]
struct Section {
    shown: RefCell<Shown>,
    /// The read of the list that is under way.
    question: Question,
}

/// The sentence under the combo: why the list is short.
fn note_for(rows: &[Row], listing: &Listing) -> String {
    let unreadable = match listing {
        Listing::Failed(sentence) => return sentence.clone(),
        Listing::Reading => return "Reading your saved variants...".to_owned(),
        Listing::Read { unreadable } => *unreadable,
    };
    match unreadable {
        0 => {}
        1 => {
            return "1 saved variant of this material cannot be read by this version and is not listed."
                .to_owned();
        }
        count => {
            return format!(
                "{count} saved variants of this material cannot be read by this version and are not listed."
            );
        }
    }
    let lead = if rows.iter().any(|row| row.saved) {
        return String::new();
    } else if rows.is_empty() {
        "This material has no variants yet."
    } else if rows
        .iter()
        .all(|row| row.variant.provenance == VariantProvenance::MaterialDefault)
    {
        "No variants besides the material's own color yet."
    } else {
        "You have saved no variants of this material yet."
    };
    format!(
        "{lead} Set a color for a design in the Stone tab and use Save as Variant to keep it here."
    )
}

fn renamed_text(old: &str, new: &str) -> String {
    format!("Renamed the variant '{old}' to '{new}'.")
}

fn deleted_text(name: &str) -> String {
    format!("Deleted the variant '{name}'. Designs that use it keep their own copy.")
}

fn duplicated_text(name: &str) -> String {
    format!("Saved the variant '{name}'. You can rename or delete it here.")
}

/// The saved variants of `material`, or the sentence for a list that could not be read.
fn read_rows(db: &Database, material: &str) -> Result<ColorVariantListing, String> {
    db.color_variants()
        .listing(material)
        .map_err(|error| format!("{UNREAD}: {error:#}."))
}

/// Whether the prompt open for the row `key` ("" for none) still has that row in `rows`.
fn prompt_stays(key: &str, rows: &[ColorVariantRow]) -> bool {
    key.is_empty() || rows.iter().any(|row| row.key == key)
}

/// The window's row of `row`; `token` is the revision of the stored row behind it, which only a
/// saved variant hands on.
fn window_row(row: &Row, token: Option<&str>) -> ColorVariantRow {
    ColorVariantRow {
        key: row.variant.key.as_str().into(),
        edit_token: token.filter(|_| row.saved).unwrap_or_default().into(),
        label: row.variant.label.as_str().into(),
        detail: row.detail.as_str().into(),
        swatch: slint::Color::from_rgb_u8(row.swatch[0], row.swatch[1], row.swatch[2]),
        estimated: row.estimated,
        tip: row.tip.as_str().into(),
    }
}

/// Shows the rows and the note of the material now listed.
fn present(ui: &MainWindow, section: &Section) {
    let (model_rows, note, listing) = {
        let shown = section.shown.borrow();
        let rows = rows_for(&host_of(&shown.material, &shown.custom), &shown.saved);
        let model_rows = rows
            .iter()
            .map(|row| window_row(row, shown.targets.get(&row.variant.key).map(Target::token)))
            .collect::<Vec<_>>();
        let note = note_for(&rows, &shown.listing);
        (model_rows, note, shown.listing.clone())
    };
    let model = ui.global::<ColorVariantsModel>();
    if !prompt_stays(&model.get_prompt_key(), &model_rows) {
        model.set_prompt_key(SharedString::new());
    }
    sync_rows(
        &model.get_rows(),
        model_rows,
        |row| row.key.clone(),
        |rows| model.set_rows(rows),
    );
    model.set_note(note.into());
    model.set_note_urgent(matches!(listing, Listing::Failed(_)));
    model.set_reading(listing == Listing::Reading);
}

/// Puts the answer of a read on screen.
fn land_read(ui: &MainWindow, section: &Section, answer: Result<ColorVariantListing, String>) {
    section.shown.borrow_mut().land(answer);
    present(ui, section);
}

/// Reads the saved variants of the listed material over the vault desk.
fn ask(ui: &MainWindow, section: &Rc<Section>) {
    let material = section.shown.borrow().material.clone();
    let asked = section.question.ask();
    let section = Rc::clone(section);
    vault_desk::read(
        ui,
        asked,
        move |vault| vault.read(|db| read_rows(db, &material)),
        move |ui: &MainWindow, answer| {
            land_read(ui, &section, background::settled(answer, UNREAD));
        },
    );
}

/// What a finished write leaves on screen: `rows` is the material's list read by the same job.
fn land_write<T>(
    ui: &MainWindow,
    section: &Section,
    material: &str,
    answer: Result<(T, Result<ColorVariantListing, String>), String>,
    told: impl FnOnce(&MainWindow, T),
) {
    ui.global::<ColorVariantsModel>().set_saving(false);
    match answer {
        Err(sentence) => show_toast(ui, &sentence, MessageKind::Error),
        Ok((value, rows)) => {
            let listed = section.shown.borrow_mut().land_for(material, rows);
            if listed {
                // A read asked before this write may hold the list as it was.
                section.question.withdraw();
                present(ui, section);
            }
            saved_variants_changed(ui, material);
            told(ui, value);
        }
    }
}

/// Runs `edit` as one library write and lists the material again from the same job. It does
/// nothing while another write is under way. `what` is said when the job is lost.
fn write<T: Send + 'static>(
    ui: &MainWindow,
    section: &Rc<Section>,
    what: &'static str,
    edit: impl FnOnce(&Database) -> anyhow::Result<T> + Send + 'static,
    told: impl FnOnce(&MainWindow, T) + 'static,
) {
    let model = ui.global::<ColorVariantsModel>();
    if model.get_saving() {
        return;
    }
    model.set_saving(true);
    let material = section.shown.borrow().material.clone();
    let read_for = material.clone();
    let section = Rc::clone(section);
    vault_desk::write(
        ui,
        move |vault| {
            vault.write(|db| {
                let value = edit(db).map_err(|error| format!("{error:#}"))?;
                Ok::<_, String>((value, read_rows(db, &read_for)))
            })
        },
        move |ui: &MainWindow, answer| {
            land_write(
                ui,
                &section,
                &material,
                background::settled(answer, what),
                told,
            );
        },
    );
}

/// Lists the materials, selects `wanted` (the first when it is not listed) and pushes its rows.
fn open(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    section: &Rc<Section>,
    wanted: &str,
) {
    let custom = RenderContext::custom_catalog(render_ctx);
    let names = material_names(&custom);
    let at = index_of(&names, wanted);
    let model = ui.global::<ColorVariantsModel>();
    let entries: Vec<SharedString> = names
        .iter()
        .map(|name| SharedString::from(name.as_str()))
        .collect();
    set_options(&model.get_materials(), &entries, |materials| {
        model.set_materials(materials);
    });
    model.set_material_index(i32::try_from(at).unwrap_or(0));
    {
        let mut shown = section.shown.borrow_mut();
        shown.select_material(names.get(at).cloned().unwrap_or_default());
        shown.materials = names;
        shown.custom = custom;
    }
    present(ui, section);
    ask(ui, section);
}

/// Registers the callbacks of `ColorVariantsModel`.
pub(in crate::gui) fn setup(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let model = ui.global::<ColorVariantsModel>();

    let section = Rc::new(Section::default());
    let (weak, ctx, opened) = (ui.as_weak(), Arc::clone(render_ctx), Rc::clone(&section));
    model.on_opened(move |wanted| {
        if let Some(ui) = weak.upgrade() {
            open(&ui, &ctx, &opened, wanted.as_str());
        }
    });

    let (weak, selected) = (ui.as_weak(), Rc::clone(&section));
    model.on_material_selected(move |index| {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut shown = selected.shown.borrow_mut();
        let chosen = usize::try_from(index)
            .ok()
            .and_then(|at| shown.materials.get(at).cloned());
        if let Some(name) = chosen {
            if name != shown.material {
                shown.select_material(name);
            }
            drop(shown);
            present(&ui, &selected);
            ask(&ui, &selected);
        }
    });

    setup_rename(ui, &section);
    setup_delete(ui, &section);
    setup_duplicate(ui, &section);
}

/// What a finished rename or delete says: `changed` is false when the row the prompt named is
/// not the stored one any more.
fn land_edit(ui: &MainWindow, changed: bool, done: &str, kind: MessageKind) {
    if !changed {
        show_toast(ui, STALE_TARGET, MessageKind::Error);
        return;
    }
    show_toast(ui, done, kind);
    let model = ui.global::<ColorVariantsModel>();
    model.set_edits_done(model.get_edits_done().wrapping_add(1));
}

/// An editable copy of the listed variant `key`, built in or saved; `None` for an unknown key.
fn copy_for(shown: &Shown, key: &str) -> Option<ColorVariant> {
    let built_in = built_in_variants(&shown.material);
    let listed: Vec<&ColorVariant> = built_in.iter().chain(&shown.saved).collect();
    let variant = listed.iter().find(|variant| variant.key == key)?;
    let taken: Vec<String> = listed.iter().map(|listed| listed.label.clone()).collect();
    Some(copy_of(variant, &taken))
}

/// Registers "Rename" of a saved revision.
fn setup_rename(ui: &MainWindow, section: &Rc<Section>) {
    let (weak, section) = (ui.as_weak(), Rc::clone(section));
    ui.global::<ColorVariantsModel>()
        .on_rename_requested(move |key, token, name| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let target = section.shown.borrow().targets.resolve(&key, &token).cloned();
            let Some(target) = target else {
                show_toast(&ui, STALE_TARGET, MessageKind::Error);
                return;
            };
            let name = name.trim().to_owned();
            let done = renamed_text(target.label(), &name);
            let row = target.row().clone();
            write(
                &ui,
                &section,
                "The variant could not be renamed",
                move |db| {
                    edit_user_color_variant_if_current(db, &row, VariantEdit::Rename(&name))
                },
                move |ui, changed| land_edit(ui, changed, &done, MessageKind::Success),
            );
        });
}

/// Registers "Delete" of a saved revision.
fn setup_delete(ui: &MainWindow, section: &Rc<Section>) {
    let (weak, section) = (ui.as_weak(), Rc::clone(section));
    ui.global::<ColorVariantsModel>()
        .on_delete_requested(move |key, token| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let target = section.shown.borrow().targets.resolve(&key, &token).cloned();
            let Some(target) = target else {
                show_toast(&ui, STALE_TARGET, MessageKind::Error);
                return;
            };
            let done = deleted_text(target.label());
            let row = target.row().clone();
            write(
                &ui,
                &section,
                "The variant could not be deleted",
                move |db| edit_user_color_variant_if_current(db, &row, VariantEdit::Delete),
                move |ui, changed| land_edit(ui, changed, &done, MessageKind::Info),
            );
        });
}

/// Registers "Duplicate" of any row.
fn setup_duplicate(ui: &MainWindow, section: &Rc<Section>) {
    let (weak, section) = (ui.as_weak(), Rc::clone(section));
    ui.global::<ColorVariantsModel>()
        .on_duplicate_requested(move |key| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let copy = copy_for(&section.shown.borrow(), &key);
            let Some(copy) = copy else {
                return;
            };
            let done = duplicated_text(&copy.label);
            write(
                &ui,
                &section,
                "The variant could not be saved",
                move |db| save_user_color_variant(db, &copy),
                move |ui, _key| show_toast(ui, &done, MessageKind::Success),
            );
        });
}

#[cfg(test)]
mod tests;
