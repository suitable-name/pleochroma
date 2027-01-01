//! Writes a plan as text; the reading half is in the parent.

use super::super::{
    axis::axis_to_dto_planned,
    convert::{self, CandidateSource, layout_to_dto, rough_to_dto, settings_to_dto},
    dto::{
        BASE_SCHEMA_VERSION, PoseChoiceDto, ROUGH_PLAN_FORMAT, RoughColourDto, SavedDesignDto,
        SavedPlanDto, SourceFrameDto,
    },
    hull_base,
};
use super::{LoadedPlan, document_text, parse_and_validate_plan};
use crate::rough_plan::{
    PlanSettings, RoughLayout, RoughModel, orientation::PlanSettingsOverrides,
};

/// One layout to save and the rank (1-based) it had in the plan it came from.
pub struct RankedLayout<'a> {
    /// The rank in the original plan.
    pub rank: usize,
    /// The layout.
    pub layout: &'a RoughLayout,
}

/// Everything [`serialize_plan_to_toml`] writes into a plan file.
pub struct SerializeInput<'a> {
    /// The plan's name.
    pub name: &'a str,
    /// Unix timestamp (seconds) of the save.
    pub created_at: i64,
    /// The stamp of the library whose entry ids the plan uses, if known.
    pub library_id: Option<u32>,
    /// The modelled rough.
    pub model: &'a RoughModel,
    /// The material's name.
    pub material_name: &'a str,
    /// The weighed carat, if entered.
    pub weighed_ct: Option<f64>,
    /// The planning settings (they carry the specific gravity).
    pub settings: &'a PlanSettings,
    /// Where the candidate designs came from.
    pub candidate_source: CandidateSource,
    /// The used designs with their fingerprints.
    pub designs: &'a [SavedDesignDto],
    /// The layouts to save, best first.
    pub layouts: &'a [RankedLayout<'a>],
}

/// Writes a plan document. The values are written as they are; use
/// [`serialize_checked_plan_with_planned`] to also prove the text reads back.
///
/// # Errors
///
/// Returns an error if the TOML writer fails.
pub fn serialize_plan_to_toml(input: &SerializeInput<'_>) -> Result<String, String> {
    serialize_plan_with_overrides(input, &PlanSettingsOverrides::default())
}

/// [`serialize_plan_to_toml`] with the Crystal Axis settings of the plan.
///
/// Its rule and the rules and Reasons of its designs go into the `axis` table. (The rough's
/// orientation is the model's.) A plan with default settings and no orientation is written
/// exactly as without them.
///
/// # Errors
///
/// Returns an error if the TOML writer fails.
pub fn serialize_plan_with_overrides(
    input: &SerializeInput<'_>,
    overrides: &PlanSettingsOverrides,
) -> Result<String, String> {
    serialize_plan_with_planned(input, overrides, None)
}

/// [`serialize_plan_with_overrides`] with the rules the layouts were planned with (`planned`).
///
/// They are written to `[axis.planned]` only when they differ from `overrides`, so the warning
/// "Rules changed since planning" survives a save and a reopen.
///
/// # Errors
///
/// Returns an error if the TOML writer fails.
pub fn serialize_plan_with_planned(
    input: &SerializeInput<'_>,
    overrides: &PlanSettingsOverrides,
    planned: Option<&PlanSettingsOverrides>,
) -> Result<String, String> {
    document_text(&plan_document(input, overrides, planned))
}

fn plan_document(
    input: &SerializeInput<'_>,
    overrides: &PlanSettingsOverrides,
    planned: Option<&PlanSettingsOverrides>,
) -> SavedPlanDto {
    let rough = rough_to_dto(
        input.model,
        input.material_name,
        input.settings.specific_gravity,
        input.weighed_ct,
    );
    let mut doc = SavedPlanDto {
        format: ROUGH_PLAN_FORMAT.to_string(),
        version: BASE_SCHEMA_VERSION,
        name: input.name.to_string(),
        created_at: input.created_at,
        library_id: input.library_id,
        rough,
        settings: settings_to_dto(input.settings, input.candidate_source),
        designs: input.designs.to_vec(),
        layouts: input
            .layouts
            .iter()
            .map(|ranked| layout_to_dto(ranked.layout, ranked.rank))
            .collect(),
        colour: None,
        pose_choices: Vec::new(),
        wizard_pose_choices: Vec::new(),
        wizard_best_color: false,
        axis: axis_to_dto_planned(overrides, planned),
    };
    // The oldest version that holds the content (see `content_version`), so a plan with none of
    // the newer sections stays version 1.
    doc.version = doc.content_version();
    doc
}

/// Moves the locked stones at the end of each layout into its `locked_tail` table.
fn split_locked_tails<'a>(
    document: &mut SavedPlanDto,
    layouts: impl Iterator<Item = &'a RoughLayout>,
) {
    for (dto, layout) in document.layouts.iter_mut().zip(layouts) {
        let tail = convert::locked_tail(layout);
        dto.locked_tail = dto.stones.split_off(dto.stones.len() - tail);
    }
}

/// The sections of an opened plan that no screen edits, carried into the next save of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CarriedSections {
    /// The rough color, in rough coordinates (schema version 4).
    pub colour: Option<RoughColourDto>,
    /// The orientations the color wizard chose, by saved layout and stone position.
    pub wizard_pose_choices: Vec<PoseChoiceDto>,
    /// Whether the cutter chose "Best Color" for the stones.
    pub wizard_best_color: bool,
}

/// A plan document that was written and read back.
#[derive(Debug, Clone, PartialEq)]
pub struct WrittenPlan {
    /// The text of the document.
    pub text: String,
    /// What the loader read from `text`.
    pub plan: LoadedPlan,
}

/// The app saves the assembled result, including pieces reserved before the search.
///
/// `carried` holds the sections of an opened plan that belong to the saved rough and
/// layouts; its wizard choices are positions in `input.layouts`.
///
/// # Errors
///
/// Returns an error if writing fails or the written text does not pass the loader.
pub fn serialize_assembled_plan(
    input: &SerializeInput<'_>,
    overrides: &PlanSettingsOverrides,
    planned: Option<&PlanSettingsOverrides>,
    source_frame: Option<SourceFrameDto>,
    carried: &CarriedSections,
) -> Result<WrittenPlan, String> {
    let mut document = plan_document(input, overrides, planned);
    if let Some(frame) = source_frame {
        document.rough.source_frame = Some(frame);
    }
    document.colour.clone_from(&carried.colour);
    document
        .wizard_pose_choices
        .clone_from(&carried.wizard_pose_choices);
    document.wizard_best_color = carried.wizard_best_color;
    split_locked_tails(
        &mut document,
        input.layouts.iter().map(|ranked| ranked.layout),
    );
    document.version = document.content_version();
    let text = document_text(&document)?;
    let plan = parse_and_validate_plan(&text).map_err(|error| {
        format!("The plan cannot be saved because it would not open again: {error}")
    })?;
    Ok(WrittenPlan { text, plan })
}

/// Writes a loaded plan back as a plan document.
///
/// Every section the loader read from the file is kept: the rough color, the pose choices, the
/// Crystal Axis rules with their planned rules and the rich stone choices (`[[axis.stones]]`:
/// locks, Reasons and free poses). The text is read back by the loader before it is returned,
/// so a written plan is one this build opens again.
///
/// # Errors
///
/// Returns an error if writing fails or the written text does not pass the loader.
pub fn serialize_loaded_plan(plan: &LoadedPlan) -> Result<String, String> {
    let ranked: Vec<RankedLayout<'_>> = plan
        .layouts
        .iter()
        .enumerate()
        .map(|(index, layout)| RankedLayout {
            rank: index + 1,
            layout,
        })
        .collect();
    let input = SerializeInput {
        name: &plan.name,
        created_at: plan.created_at,
        library_id: plan.library_id,
        model: &plan.model,
        material_name: &plan.material_name,
        weighed_ct: plan.weighed_ct,
        settings: &plan.settings,
        candidate_source: plan.candidate_source,
        designs: &plan.designs,
        layouts: &ranked,
    };
    let mut document = plan_document(&input, &plan.overrides, plan.planned_rules.as_ref());
    document.rough.source_frame = plan.source_frame.map(hull_base::frame_dto);
    document.colour.clone_from(&plan.colour);
    document.pose_choices.clone_from(&plan.pose_choices);
    document
        .wizard_pose_choices
        .clone_from(&plan.wizard_pose_choices);
    document.wizard_best_color = plan.wizard_best_color;
    // The loader keeps the `[[axis.stones]]` choices in `overrides.stones` beside the box
    // poses; the file form holds them in the `[axis]` table of their own.
    super::super::set_axis_stones(&mut document, plan);
    split_locked_tails(&mut document, plan.layouts.iter());
    document.version = document.content_version();
    let text = document_text(&document)?;
    parse_and_validate_plan(&text).map_err(|error| {
        format!("The plan cannot be saved because it would not open again: {error}")
    })?;
    Ok(text)
}

/// [`serialize_plan_to_toml`], then reads the text back with the loader, so a plan that
/// could not be opened again is never stored.
///
/// # Errors
///
/// Returns an error if writing fails or the written text does not pass the loader.
pub fn serialize_checked_plan(input: &SerializeInput<'_>) -> Result<String, String> {
    serialize_checked_plan_with(input, &PlanSettingsOverrides::default())
}

/// [`serialize_checked_plan`] with the Crystal Axis settings of the plan (see
/// [`serialize_plan_with_overrides`]).
///
/// # Errors
///
/// Returns an error if writing fails or the written text does not pass the loader.
pub fn serialize_checked_plan_with(
    input: &SerializeInput<'_>,
    overrides: &PlanSettingsOverrides,
) -> Result<String, String> {
    serialize_checked_plan_with_planned(input, overrides, None)
}

/// Writes a plan with its current and planned rules, then validates it with the loader.
///
/// See [`serialize_plan_with_planned`] for how the rules are stored.
///
/// # Errors
///
/// Returns an error if writing fails or the written text does not pass the loader.
pub fn serialize_checked_plan_with_planned(
    input: &SerializeInput<'_>,
    overrides: &PlanSettingsOverrides,
    planned: Option<&PlanSettingsOverrides>,
) -> Result<String, String> {
    let text = serialize_plan_with_planned(input, overrides, planned)?;
    parse_and_validate_plan(&text)
        .map_err(|e| format!("The plan cannot be saved because it would not open again: {e}"))?;
    Ok(text)
}
