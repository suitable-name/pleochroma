//! Input parsing, validation and the material list for rough planning.

#[cfg(test)]
mod tests;

use super::{carat::NO_WEIGHING_MESSAGE, cuts::fmt_num, problem::FieldProblem};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{material::built_in_specific_gravity, rough_plan::PlanSettings};

/// The material the planner selects on its first open.
pub const DEFAULT_MATERIAL: &str = "Quartz";

/// The most the kerf, allowance and skin fields take, in mm. A saw kerf, a polishing
/// allowance or a rough skin beyond this is a typing slip, and a huge value would only
/// make the planner find nothing.
pub const MAX_LOSS_MM: f64 = 50.0;

/// The most the minimum-width field takes, in mm.
pub const MAX_MIN_WIDTH_MM: f64 = 1000.0;

/// Shown when the rough has no size yet.
pub const NO_SIZE_MESSAGE: &str = "Enter the rough size in mm.";

/// Shown while a cut field holds text that is not a number.
pub const BAD_CUT_FIELD_MESSAGE: &str = "A cut field does not hold a number yet.";

/// Shown when no material with a known specific gravity is picked.
pub const PICK_MATERIAL_MESSAGE: &str = "Pick a material with a known specific gravity.";

/// Starts the message of a Fit to weight that could not scale the model.
pub const FIT_FAILED_PREFIX: &str = "Fit to weight failed:";

/// Shown when the model was edited while a mesh rough was being scaled for Fit to weight.
pub const MODEL_CHANGED_MESSAGE: &str =
    "The model changed while it was being scaled. Press Fit to weight again.";

/// Whether `text` is a message about the inputs rather than one about a run or the library.
///
/// The input messages are the rough size, a cut field, the plan form, the material and a
/// Fit to weight that did not go through. Such a message is out of date as soon as an
/// input changes; the others are not.
#[must_use]
pub fn is_input_message(text: &str) -> bool {
    const FIELD_PREFIXES: [&str; 12] = [
        "Rough X must",
        "Rough Y must",
        "Rough Z must",
        "Diameter must",
        "Length must",
        "Scan Plan Time Limit",
        "Kerf",
        "Allowance",
        "Skin",
        "The skin",
        "Minimum width",
        "Weighed carat",
    ];
    matches!(
        text,
        NO_SIZE_MESSAGE
            | BAD_CUT_FIELD_MESSAGE
            | PICK_MATERIAL_MESSAGE
            | MODEL_CHANGED_MESSAGE
            | NO_WEIGHING_MESSAGE
    ) || text.starts_with(FIT_FAILED_PREFIX)
        || FIELD_PREFIXES.iter().any(|prefix| text.starts_with(prefix))
}

/// One entry of the material list: a name and its known specific gravity.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialChoice {
    /// The material's name.
    pub name: String,
    /// Its specific gravity.
    pub specific_gravity: f64,
}

/// The plan form as typed: everything [`PlanForm::parse`] needs.
#[derive(Debug, Clone, Default)]
pub struct FormFields {
    /// The saw kerf, in mm.
    pub kerf_mm: String,
    /// The allowance per side, in mm.
    pub allowance_mm: String,
    /// The rough skin, in mm.
    pub skin_mm: String,
    /// The minimum stone width, in mm.
    pub min_width_mm: String,
    /// The weighed carat ("" when not weighed).
    pub weighed_ct: String,
    /// The design cap as the spin box holds it.
    pub max_designs: i32,
    /// The stone cap as the spin box holds it (0 = no limit).
    pub max_stones: i32,
    /// The picked row of the material list (negative for none).
    pub material_index: i32,
}

/// A validated plan form.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanForm {
    /// Design cap, stone cap, losses, minimum width and specific gravity.
    pub settings: PlanSettings,
    /// The chosen material's name.
    pub material_name: String,
    /// The weighed carat of the rough, if one was entered.
    pub weighed_ct: Option<f64>,
}

/// Parses one number typed into a field that is measured in `unit` ("mm", "degrees").
///
/// "4,5" and "4.5" both read as 4.5. The unit is named in the message for text that is
/// not a number, so a field of angles never asks for millimetres.
///
/// # Errors
///
/// Returns the message for `label`'s field when the text is not a finite number.
pub fn parse_with_unit(text: &str, label: &str, unit: &str) -> Result<f64, String> {
    let value: f64 = text
        .trim()
        .replace(',', ".")
        .parse()
        .map_err(|_| format!("{label} must be a number in {unit}."))?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(format!("{label} must be a finite number."))
    }
}

/// Parses one millimetre field ("4,5" and "4.5" both read as 4.5).
///
/// # Errors
///
/// Returns the message for `label`'s field when the text is not a finite number.
pub fn parse_mm(text: &str, label: &str) -> Result<f64, String> {
    parse_with_unit(text, label, "mm")
}

/// Parses the weighed carat field: empty is "not weighed".
///
/// # Errors
///
/// Returns the problem of the `carat` field for text that is not a positive number.
pub fn parse_weighed(text: &str) -> Result<Option<f64>, FieldProblem> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let value: f64 = text
        .trim()
        .replace(',', ".")
        .parse()
        .map_err(|_| "Weighed carat must be a number in ct.".to_string())
        .map_err(FieldProblem::in_field("carat"))?;
    if value.is_finite() && value > 0.0 {
        Ok(Some(value))
    } else {
        Err(FieldProblem {
            field: "carat",
            message: "Weighed carat must be greater than 0 ct.".to_string(),
        })
    }
}

/// Fails when `value` is above `limit_mm`, naming the field.
fn check_at_most(value: f64, limit_mm: f64, label: &str) -> Result<(), String> {
    if value > limit_mm {
        Err(format!("{label} must be at most {limit_mm} mm."))
    } else {
        Ok(())
    }
}

impl PlanForm {
    /// Validates the typed form against the material list. `Err` names the field and carries
    /// the message for `error_text`. The rough itself is validated by the model, not here.
    ///
    /// # Errors
    ///
    /// Returns the problem of the first invalid field.
    pub fn parse(fields: &FormFields, choices: &[MaterialChoice]) -> Result<Self, FieldProblem> {
        let kerf_mm =
            parse_mm(&fields.kerf_mm, "Kerf").map_err(FieldProblem::in_field("kerf"))?;
        let allowance_mm = parse_mm(&fields.allowance_mm, "Allowance")
            .map_err(FieldProblem::in_field("allowance"))?;
        let skin_mm =
            parse_mm(&fields.skin_mm, "Skin").map_err(FieldProblem::in_field("skin"))?;
        let min_width_mm = parse_mm(&fields.min_width_mm, "Minimum width")
            .map_err(FieldProblem::in_field("min-width"))?;
        let losses = [(kerf_mm, "kerf"), (allowance_mm, "allowance"), (skin_mm, "skin")];
        if let Some((_, field)) = losses.into_iter().find(|&(value, _)| value < 0.0) {
            return Err(FieldProblem {
                field,
                message: "Kerf, allowance and skin cannot be negative.".to_string(),
            });
        }
        if min_width_mm <= 0.0 {
            return Err(FieldProblem {
                field: "min-width",
                message: "Minimum width must be greater than 0 mm.".to_string(),
            });
        }
        check_at_most(kerf_mm, MAX_LOSS_MM, "Kerf").map_err(FieldProblem::in_field("kerf"))?;
        check_at_most(allowance_mm, MAX_LOSS_MM, "Allowance")
            .map_err(FieldProblem::in_field("allowance"))?;
        check_at_most(skin_mm, MAX_LOSS_MM, "Skin").map_err(FieldProblem::in_field("skin"))?;
        check_at_most(min_width_mm, MAX_MIN_WIDTH_MM, "Minimum width")
            .map_err(FieldProblem::in_field("min-width"))?;
        let weighed_ct = parse_weighed(&fields.weighed_ct)?;
        let choice = usize::try_from(fields.material_index)
            .ok()
            .and_then(|i| choices.get(i))
            .ok_or_else(|| FieldProblem {
                field: "material",
                message: PICK_MATERIAL_MESSAGE.to_string(),
            })?;
        let max_designs = u8::try_from(fields.max_designs.clamp(1, 99)).unwrap_or(1);
        let max_stones = u8::try_from(fields.max_stones.clamp(0, 99)).unwrap_or(0);
        Ok(Self {
            settings: PlanSettings {
                max_designs,
                max_stones,
                kerf_mm,
                allowance_mm,
                skin_mm,
                min_width_mm,
                specific_gravity: choice.specific_gravity,
            },
            material_name: choice.name.clone(),
            weighed_ct,
        })
    }
}

/// Fails when the form's losses leave nothing of a rough with these `extents`.
///
/// The `extents` are the bounding-box sides, in mm: the skin on both sides of the
/// smallest side, the skin and the allowance together on both sides of it, or a minimum
/// width that is larger than the rough's largest side.
///
/// # Errors
///
/// Returns the message for `error_text`, naming the fields that cannot be met.
pub fn check_skin(settings: &PlanSettings, extents: [f64; 3]) -> Result<(), String> {
    let smallest = extents.iter().copied().fold(f64::INFINITY, f64::min);
    let largest = extents.iter().copied().fold(0.0_f64, f64::max);
    if 2.0 * settings.skin_mm >= smallest {
        return Err("The skin allowance leaves nothing of the rough.".to_string());
    }
    if 2.0 * (settings.skin_mm + settings.allowance_mm) >= smallest {
        return Err(format!(
            "Skin plus allowance ({} mm a side) leaves nothing of the rough: its smallest side is {} mm.",
            fmt_num(settings.skin_mm + settings.allowance_mm, 2),
            fmt_num(smallest, 2)
        ));
    }
    if settings.min_width_mm > largest {
        return Err(format!(
            "Minimum width ({} mm) is larger than the rough's largest side ({} mm).",
            fmt_num(settings.min_width_mm, 2),
            fmt_num(largest, 2)
        ));
    }
    Ok(())
}

/// The limit of a plan that was stopped at `stopped_at` seconds and is planned again with more
/// time: twice that, at most `most`; `None` when that is not more.
#[must_use]
pub const fn more_time(stopped_at: u32, most: u32) -> Option<u32> {
    let doubled = stopped_at.saturating_mul(2);
    let next = if doubled > most { most } else { doubled };
    if next > stopped_at { Some(next) } else { None }
}

/// The plan settings, the material's name and the weighed carat the form `fields` holds.
///
/// These are what a run, or a saved plan, is made of besides the model. `shown_carat` is
/// the carat text the window last wrote itself (see [`super::carat::typed_of`]): a field
/// still holding it is not a weighing.
///
/// # Errors
///
/// Returns the problem of the first invalid field.
pub fn current_settings(
    mut fields: FormFields,
    shown_carat: Option<&str>,
    choices: &[MaterialChoice],
) -> Result<(PlanSettings, String, Option<f64>), FieldProblem> {
    fields.weighed_ct = super::carat::typed_of(shown_carat, &fields.weighed_ct).to_owned();
    let form = PlanForm::parse(&fields, choices)?;
    Ok((form.settings, form.material_name, form.weighed_ct))
}

/// Puts `choices` in the order the list shows: alphabetical by material name, case-insensitive.
///
/// It uses [`crate::material::compare_material_names`], the comparison every material
/// list uses. Everything that reads `choices` by position (the form's index, a saved
/// plan's material) goes through the sorted list, so the order is free.
pub fn sort_choices(choices: &mut [MaterialChoice]) {
    choices.sort_by(|a, b| crate::material::compare_material_names(&a.name, &b.name));
}

/// The built-in materials with a known specific gravity, alphabetical. Needs no database.
#[must_use]
pub fn built_in_choices() -> Vec<MaterialChoice> {
    let mut choices: Vec<MaterialChoice> = Vec::new();
    for material in GemMaterial::all_materials() {
        if let Some(sg) = built_in_specific_gravity(&material.name)
            && !choices
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(&material.name))
        {
            choices.push(MaterialChoice {
                name: material.name.clone(),
                specific_gravity: sg.representative,
            });
        }
    }
    sort_choices(&mut choices);
    choices
}

/// What [`append_custom_materials`] appends to the name of a catalogue material whose name
/// is already taken in the list.
pub const CATALOG_SUFFIX: &str = " (catalog)";

/// The built-in material whose whole name, or whole second name
/// (`GemMaterial::alias_target`), is `name` in any letter case.
///
/// Unlike `GemMaterial::by_name` it never takes a material whose name merely occurs inside
/// `name`: another host would color a preview or rule a plan with another stone's optics.
#[must_use]
pub fn built_in_material(name: &str) -> Option<GemMaterial> {
    let name = name.trim();
    let wanted = GemMaterial::alias_target(name).unwrap_or(name);
    GemMaterial::built_in()
        .iter()
        .find(|material| material.name.eq_ignore_ascii_case(wanted))
        .cloned()
}

/// The built-in material the material list shows as `name` ([`built_in_choices`]), if any.
#[must_use]
pub fn listed_built_in(name: &str) -> Option<GemMaterial> {
    GemMaterial::built_in()
        .iter()
        .find(|material| {
            material.name.eq_ignore_ascii_case(name)
                && built_in_specific_gravity(&material.name).is_some()
        })
        .cloned()
}

/// What a name of the material list stands for.
#[derive(Debug, Clone)]
pub enum ListedMaterial<T> {
    /// A built-in material.
    BuiltIn(Box<GemMaterial>),
    /// A catalogue material, as the lookup gave it.
    Catalogue(T),
}

/// The material `name` of the material list stands for, `None` when there is none.
///
/// `catalogue` looks a catalogue material up by its stored name. A listed built-in name is the
/// built-in (a catalogue material of that name is listed with [`CATALOG_SUFFIX`]); else the
/// catalogue material of the name, with or without the suffix; else the built-in of that whole
/// name or second name. A name that only contains a material's name stands for nothing.
#[must_use]
pub fn listed_material<T>(
    name: &str,
    catalogue: impl Fn(&str) -> Option<T>,
) -> Option<ListedMaterial<T>> {
    if let Some(material) = listed_built_in(name) {
        return Some(ListedMaterial::BuiltIn(Box::new(material)));
    }
    catalogue(name)
        .or_else(|| name.strip_suffix(CATALOG_SUFFIX).and_then(&catalogue))
        .map(ListedMaterial::Catalogue)
        .or_else(|| {
            built_in_material(name).map(|material| ListedMaterial::BuiltIn(Box::new(material)))
        })
}

/// Appends the catalogue materials `rows` to `choices`.
///
/// A row is a name and a recorded specific gravity. A row without a usable specific
/// gravity is skipped, and a name that is already taken gets [`CATALOG_SUFFIX`]. The
/// list is not re-sorted here: the caller sorts it once everything is in ([`sort_choices`]).
pub fn append_custom_materials<S: Into<f64>>(
    choices: &mut Vec<MaterialChoice>,
    rows: impl IntoIterator<Item = (String, Option<S>)>,
) {
    for (name, gravity) in rows {
        let sg: Option<f64> = gravity.map(S::into);
        let Some(sg) = sg else {
            continue;
        };
        if !sg.is_finite() || sg <= 0.0 {
            continue;
        }
        let taken = choices.iter().any(|c| c.name.eq_ignore_ascii_case(&name));
        let name = if taken {
            format!("{name}{CATALOG_SUFFIX}")
        } else {
            name
        };
        choices.push(MaterialChoice {
            name,
            specific_gravity: sg,
        });
    }
}
