//! The material editor's render-physics sections beyond the curves: the inclusion families and
//! the play-of-color structure of a custom material, and the [`PhysicsForm`] that gathers all
//! three sections for Save.
//!
//! The state lives in `InclusionFamiliesModel` and `StructureParamsModel`; the family list is
//! edited only through this module's callbacks (so the rules apply to the screen and to the
//! tests alike), the structure fields are bound straight to their sliders. [`push_row`] fills
//! the sections when the dialog's pre-fill is pushed and [`read_form`] reads them when Save runs.
//! No database here.

use super::curves;
use crate::gui::model_sync::{push_rows, tracked_rows};
use crate::{
    FamilyRow, InclusionFamiliesModel, MainWindow, StructureParamsModel, StructureRanges,
};
use pleochroma::optics::inclusions::{
    CrystalDir, Family, FamilyKind, MAX_FAMILIES, bragg::DEFAULT_SEED,
};
use pleochroma_cut_core::material::{
    custom_structure_to_json, inclusion_families_from_json, inclusion_families_to_json,
};
use pleochroma_editor::{
    material_editor::{CurvesForm, StructureForm, form::Keep},
    structure_card::{
        COLOR_RANGE_NM, COLOR_RANGE_STEP_NM, COVERAGE_RANGE, PATTERN_LABELS, PURITY_RANGE,
        SIZE_RANGE, StructureControls, reseed,
    },
};
use pleochroma_vault::model::material::CustomMaterialRow;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::borrow::Cow;

/// The `edit_family` field ids (the same numbers `inclusion_families.slint` passes).
const FIELD_KIND: i32 = 0;
const FIELD_DIR: i32 = 1;
const FIELD_COLOR: i32 = 2;
const FIELD_TURN: i32 = 3;
const FIELD_TILT: i32 = 4;
const FIELD_STRENGTH: i32 = 5;
const FIELD_CONE: i32 = 6;
const FIELD_FORWARD: i32 = 7;

/// The spectral exponent of each color-combo entry: Grey, Slightly Blue, Blue, Strong Blue.
const COLOR_EXPONENTS: [u8; 4] = [0, 1, 2, 4];

/// A whole number of the `f32` a Slint control hands over, limited to `0..=max`.
fn choice(value: f32, max: i32) -> i32 {
    pleochroma::cast::f32_to_i32(value.clamp(-1000.0, 1000.0).round()).clamp(0, max)
}

/// A family a new "Add Family" starts with: growth tubes along the crystal axis.
const fn new_family_row() -> FamilyRow {
    family_to_row(&Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.15,
        p: 0,
        lobe: 0.15,
        rho: 0.3,
    })
}

/// The editor row of a stored family.
pub(super) const fn family_to_row(family: &Family) -> FamilyRow {
    let (dir, turn, tilt) = match family.dir {
        CrystalDir::AlongC => (0, 0.0, 0.0),
        CrystalDir::Basal { turn_deg } => (1, turn_deg, 0.0),
        CrystalDir::AlphaAxis => (2, 0.0, 0.0),
        CrystalDir::Tilted { tilt_deg, turn_deg } => (3, turn_deg, tilt_deg),
    };
    FamilyRow {
        kind: match family.kind {
            FamilyKind::Needle => 0,
            FamilyKind::Platelet => 1,
            FamilyKind::RandomNeedle => 2,
        },
        dir,
        turn,
        tilt,
        strength: family.sigma,
        color: match family.p {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 3,
        },
        cone: family.lobe,
        forward: family.rho,
    }
}

/// The family of an editor row. Random needles have no direction.
pub(super) fn row_to_family(row: &FamilyRow) -> Family {
    let kind = match row.kind {
        1 => FamilyKind::Platelet,
        2 => FamilyKind::RandomNeedle,
        _ => FamilyKind::Needle,
    };
    let dir = match row.dir {
        _ if kind == FamilyKind::RandomNeedle => CrystalDir::AlongC,
        1 => CrystalDir::Basal { turn_deg: row.turn },
        2 => CrystalDir::AlphaAxis,
        3 => CrystalDir::Tilted {
            tilt_deg: row.tilt,
            turn_deg: row.turn,
        },
        _ => CrystalDir::AlongC,
    };
    let color = usize::try_from(row.color).unwrap_or(0).min(3);
    Family {
        kind,
        dir,
        sigma: row.strength,
        p: COLOR_EXPONENTS[color],
        lobe: row.cone,
        rho: row.forward,
    }
}

/// Applies one edit of the family editor to `row`. `false` when the field is unknown or the value
/// is not a finite number (the row is left alone).
pub(super) fn apply_edit(row: &mut FamilyRow, field: i32, value: f32) -> bool {
    if !value.is_finite() {
        return false;
    }
    match field {
        FIELD_KIND => row.kind = choice(value, 2),
        FIELD_DIR => row.dir = choice(value, 3),
        FIELD_COLOR => row.color = choice(value, 3),
        FIELD_TURN => row.turn = value.clamp(0.0, 360.0),
        FIELD_TILT => row.tilt = value.clamp(0.0, 90.0),
        FIELD_STRENGTH => row.strength = value.max(0.0),
        FIELD_CONE => row.cone = value.clamp(0.0, 1.0),
        FIELD_FORWARD => row.forward = value.clamp(0.0, 0.95),
        _ => return false,
    }
    true
}

/// The families the rows make, or `None` for no rows.
///
/// # Errors
///
/// The sentence for the toast when there are more rows than a stone holds or a family cannot
/// scatter anything.
pub(super) fn families_of(rows: &[FamilyRow]) -> Result<Option<Vec<Family>>, String> {
    if rows.is_empty() {
        return Ok(None);
    }
    if rows.len() > MAX_FAMILIES {
        return Err(format!(
            "A stone holds at most {MAX_FAMILIES} inclusion families."
        ));
    }
    let families: Vec<Family> = rows.iter().map(row_to_family).collect();
    let usable = |f: &Family| f.sigma.is_finite() && f.sigma > 0.0 && f.lobe.is_finite();
    if !families.iter().all(usable) {
        return Err("Every inclusion family needs a density above zero.".to_string());
    }
    Ok(Some(families))
}

/// The plain-sentence notes under the family list, one per line, for a material whose optical
/// character combo is at `character_idx` (0 = Isotropic, 1/2 = Uniaxial, 3/4 = Biaxial).
pub(super) fn family_notes(rows: &[FamilyRow], character_idx: i32) -> String {
    let mut notes: Vec<Cow<'static, str>> = Vec::new();
    let directed = |f: &&FamilyRow| f.kind != 2;
    if rows.iter().filter(directed).any(|f| f.dir == 2) && character_idx < 3 {
        notes.push(Cow::Borrowed(
            "Along the Alpha Axis points along the reference direction, which only a biaxial \
             material fixes. Pick another direction for this material.",
        ));
    }
    if character_idx == 0 && rows.iter().filter(directed).any(|f| f.dir != 0) {
        notes.push(Cow::Borrowed(
            "An isotropic material has no crystal axis. Set its optical character to uniaxial or \
             biaxial so the directions mean something.",
        ));
    }
    if rows.len() >= MAX_FAMILIES {
        notes.push(Cow::Owned(format!(
            "A stone holds at most {MAX_FAMILIES} families."
        )));
    }
    notes.join("\n")
}

/// A text that differs whenever the rows do, for the dialog's unsaved-changes check.
pub(super) fn rows_signature(rows: &[FamilyRow]) -> String {
    rows.iter()
        .map(|r| {
            format!(
                "{}|{}|{}|{}|{}|{}|{}|{}",
                r.kind, r.dir, r.turn, r.tilt, r.strength, r.color, r.cone, r.forward
            )
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The seed as the whole number Slint holds: the bits of the unsigned seed. Text that is no
/// seed reads as the default one.
fn seed_to_int(seed: &str) -> i32 {
    i32::from_ne_bytes(seed.parse().unwrap_or(DEFAULT_SEED).to_ne_bytes())
}

/// The seed text of the whole number Slint holds.
fn seed_from_int(seed: i32) -> String {
    u32::from_ne_bytes(seed.to_ne_bytes()).to_string()
}

/// Everything the three render-physics sections hold, as Save receives it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PhysicsForm {
    /// The per-axis curves.
    pub(super) curves: CurvesForm,
    /// What the curve fields were last filled with (the stored curves or the Cauchy seed).
    pub(super) curves_filled: CurvesForm,
    /// The inclusion family rows.
    pub(super) families: Vec<FamilyRow>,
    /// The play-of-color structure.
    pub(super) structure: StructureForm,
}

/// The families and structure sections as the texts the shared save stores.
///
/// The default keeps both stored columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SectionTexts {
    /// The inclusion families JSON; `Set(None)` clears the column.
    pub(super) families: Keep<Option<String>>,
    /// The play-of-color JSON, with the kind the material imitates; `Set(None)` clears it.
    pub(super) structure: Keep<Option<String>>,
}

impl Default for SectionTexts {
    fn default() -> Self {
        Self {
            families: Keep::Stored,
            structure: Keep::Stored,
        }
    }
}

/// The texts of the desktop's own sections.
///
/// # Errors
///
/// The sentence for the toast when a section holds something that cannot be stored.
pub(super) fn section_texts(physics: &PhysicsForm) -> Result<SectionTexts, String> {
    let families = families_of(&physics.families)?;
    let structure = physics.structure.resolve()?;
    Ok(SectionTexts {
        families: Keep::Set(families.as_deref().and_then(inclusion_families_to_json)),
        structure: Keep::Set(structure.as_ref().and_then(custom_structure_to_json)),
    })
}

impl PhysicsForm {
    /// The sections as a stored row opens them (all empty for `None`, a built-in selection).
    pub(super) fn from_row(row: Option<&CustomMaterialRow>) -> Self {
        let families = row
            .and_then(|r| r.inclusion_families_json.as_deref())
            .and_then(inclusion_families_from_json)
            .unwrap_or_default();
        let curves =
            CurvesForm::from_stored(row.and_then(|r| r.per_axis_dispersion_json.as_deref()));
        Self {
            curves_filled: curves.clone(),
            curves,
            families: families.iter().map(family_to_row).collect(),
            structure: StructureForm::from_stored(row.and_then(|r| r.structure_json.as_deref())),
        }
    }
}

/// The rows of the family editor as they stand.
fn rows_of(ui: &MainWindow) -> Vec<FamilyRow> {
    ui.global::<InclusionFamiliesModel>()
        .get_rows()
        .iter()
        .collect()
}

/// Brings the family editor's rows to `rows`, in the model the list shows.
fn set_rows(ui: &MainWindow, rows: Vec<FamilyRow>) {
    let model = ui.global::<InclusionFamiliesModel>();
    push_rows(&model.get_rows(), rows, |fresh| model.set_rows(fresh));
}

/// Fills `StructureParamsModel` from `form`.
fn push_structure(ui: &MainWindow, form: &StructureForm) {
    let model = ui.global::<StructureParamsModel>();
    let controls = &form.controls;
    model.set_enabled(controls.on);
    model.set_kind(form.kind);
    model.set_pattern(controls.pattern);
    model.set_use_size(!controls.size_auto);
    model.set_size(controls.size);
    model.set_color_low(controls.low_nm);
    model.set_color_high(controls.high_nm);
    model.set_purity(controls.purity);
    model.set_coverage(controls.coverage);
    model.set_seed(seed_to_int(&controls.seed));
}

/// The Play-of-Color section as it stands.
fn read_structure(ui: &MainWindow) -> StructureForm {
    let model = ui.global::<StructureParamsModel>();
    StructureForm {
        kind: model.get_kind(),
        controls: StructureControls {
            on: model.get_enabled(),
            pattern: model.get_pattern(),
            size_auto: !model.get_use_size(),
            size: model.get_size(),
            low_nm: model.get_color_low(),
            high_nm: model.get_color_high(),
            purity: model.get_purity(),
            coverage: model.get_coverage(),
            seed: seed_from_int(model.get_seed()),
        },
    }
}

/// Fills the three render-physics sections for the material the dialog is about to edit: the
/// stored row's data, or the empty sections for a built-in selection.
pub(super) fn push_row(ui: &MainWindow, row: Option<&CustomMaterialRow>) {
    let form = PhysicsForm::from_row(row);
    curves::push(ui, &form.curves);
    set_rows(ui, form.families);
    push_structure(ui, &form.structure);
}

/// The three sections as they stand (what the dialog's Save stores).
pub(super) fn read_form(ui: &MainWindow) -> PhysicsForm {
    PhysicsForm {
        curves: curves::read_form(ui),
        curves_filled: curves::read_filled(ui),
        families: rows_of(ui),
        structure: read_structure(ui),
    }
}

/// The ends of the Play-of-Color sliders, those of the shared card.
const fn structure_ranges() -> StructureRanges {
    StructureRanges {
        size_min: SIZE_RANGE.0,
        size_max: SIZE_RANGE.1,
        color_min: COLOR_RANGE_NM.0,
        color_max: COLOR_RANGE_NM.1,
        color_step: COLOR_RANGE_STEP_NM,
        purity_min: PURITY_RANGE.0,
        purity_max: PURITY_RANGE.1,
        coverage_min: COVERAGE_RANGE.0,
        coverage_max: COVERAGE_RANGE.1,
    }
}

/// Registers the callbacks of the family editor and of the Play-of-Color section, and sets the
/// ranges of its sliders.
pub(super) fn setup_callbacks(ui: &MainWindow) {
    let families = ui.global::<InclusionFamiliesModel>();
    families.set_max_families(i32::try_from(MAX_FAMILIES).unwrap_or(i32::MAX));
    families.set_add_hint(
        format!(
            "Add a family of needles, plates or random needles. A stone holds up to \
             {MAX_FAMILIES}."
        )
        .into(),
    );
    let weak = ui.as_weak();
    families.on_add_family(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut rows = rows_of(&ui);
        if rows.len() < MAX_FAMILIES {
            rows.push(new_family_row());
            set_rows(&ui, rows);
        }
    });
    let weak = ui.as_weak();
    families.on_remove_family(move |index| {
        let Some(ui) = weak.upgrade() else { return };
        let mut rows = rows_of(&ui);
        if let Ok(i) = usize::try_from(index)
            && i < rows.len()
        {
            rows.remove(i);
            set_rows(&ui, rows);
        }
    });
    let weak = ui.as_weak();
    families.on_edit_family(move |index, field, value| {
        let Some(ui) = weak.upgrade() else { return };
        let model = ui.global::<InclusionFamiliesModel>().get_rows();
        let Some(i) = usize::try_from(index).ok() else {
            return;
        };
        let Some(mut row) = model.row_data(i) else {
            return;
        };
        if apply_edit(&mut row, field, value) {
            model.set_row_data(i, row);
        }
    });
    // `Model::iter` registers nothing with the binding that asks, so `dirty` and the notes would
    // not follow an edit in place.
    families.on_notes(|rows, character_idx| {
        family_notes(&tracked_rows(&rows), character_idx).into()
    });
    families.on_signature(|rows| rows_signature(&tracked_rows(&rows)).into());

    let structure = ui.global::<StructureParamsModel>();
    let labels: Vec<SharedString> = PATTERN_LABELS.map(SharedString::from).to_vec();
    structure.set_pattern_labels(ModelRc::new(VecModel::from(labels)));
    structure.set_ranges(structure_ranges());
    let weak = ui.as_weak();
    structure.on_load_defaults(move |kind| {
        let Some(ui) = weak.upgrade() else { return };
        // The kind the user picked stays; everything else becomes that kind's default.
        let form = StructureForm::with_defaults(kind, true);
        push_structure(&ui, &form);
    });
    let weak = ui.as_weak();
    structure.on_reseed(move || {
        let Some(ui) = weak.upgrade() else { return };
        let mut form = read_structure(&ui);
        reseed(&mut form.controls);
        push_structure(&ui, &form);
    });
}

#[cfg(test)]
mod tests;
