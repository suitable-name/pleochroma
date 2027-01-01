//! Reading and writing whole plan documents.
//!
//! The loader is header-first: `format` and `version` are read and judged before the
//! rest of the file is parsed, so a wrong or newer file gets its own message. Then every
//! field is validated (see [`super::convert`]) and cross-checked against the rough and
//! the settings (see [`super::checks`]); a file that loads is safe to hand to the
//! renderers. No input makes it panic.

use super::{
    axis::{check_axis_version, overrides_from_dtos, planned_from_dto},
    checks::{RoughFrame, check_layout},
    convert::{
        CandidateSource, base_word, candidate_source_from_dto, check_designs, layout_from_dto,
        material_from_dto, rough_from_dto, settings_from_dto,
    },
    dto::{
        ANALYTIC_INCLUSION_SCHEMA_VERSION, BASE_SCHEMA_VERSION, COLOUR_SCHEMA_VERSION,
        CRYSTAL_AXIS_SCHEMA_VERSION, CURRENT_SCHEMA_VERSION, DesignShape, HeaderDto,
        INCLUSION_SCHEMA_VERSION, LEGACY_ROUGH_PLAN_FORMAT, LOCKED_TAIL_SCHEMA_VERSION,
        MAX_LAYOUTS, MAX_NAME_CHARS, MAX_PAYLOAD_BYTES, MESH_SCHEMA_VERSION, PoseChoiceDto,
        ROUGH_PLAN_FORMAT, RoughColourDto, SavedDesignDto, SavedLayoutDto, SavedPlanDto,
        SummaryDto,
    },
    sections::check_sections,
};
use crate::rough_plan::{
    PlanSettings, RoughBase, RoughLayout, RoughModel, orientation::PlanSettingsOverrides,
};
use pleochroma_vault::model::solid_extents::{SOLID_EXTENTS_VERSION, SolidExtents};
use std::{borrow::Cow, collections::BTreeSet, ops::Range};

mod write;

pub use write::{
    CarriedSections, RankedLayout, SerializeInput, WrittenPlan, serialize_assembled_plan,
    serialize_checked_plan, serialize_checked_plan_with, serialize_checked_plan_with_planned,
    serialize_loaded_plan, serialize_plan_to_toml, serialize_plan_with_overrides,
    serialize_plan_with_planned,
};

/// Significant digits kept in a design fingerprint.
const FINGERPRINT_DIGITS: usize = 9;

/// A plan file that passed every check, in core types.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedPlan {
    /// The schema version in the file's header.
    pub version: u32,
    /// The name stored in the file.
    pub name: String,
    /// The creation time stored in the file (Unix seconds).
    pub created_at: i64,
    /// The stamp of the library that wrote the file, if it recorded one.
    pub library_id: Option<u32>,
    /// The modelled rough.
    pub model: RoughModel,
    /// The original scan coordinates of a normalized imported rough.
    pub source_frame: Option<crate::rough_plan::shape::hull::SourceFrame>,
    /// The material's name.
    pub material_name: String,
    /// The weighed carat, if one was entered.
    pub weighed_ct: Option<f64>,
    /// The planning settings, with the material's specific gravity.
    pub settings: PlanSettings,
    /// Where the candidate designs came from (the library filter when the file says
    /// nothing).
    pub candidate_source: CandidateSource,
    /// The designs the layouts use, with their fingerprints.
    pub designs: Vec<SavedDesignDto>,
    /// The saved layouts, best rank first.
    pub layouts: Vec<RoughLayout>,
    /// The rough color the file carries (schema version 4), checked by the loader.
    ///
    /// The library stores it beside the plan, not in the plan's payload (see `sections`).
    pub colour: Option<RoughColourDto>,
    /// The stone orientation choices the file carries (schema version 4), each checked against
    /// `layouts`.
    pub pose_choices: Vec<PoseChoiceDto>,
    /// The orientations the color wizard chose, each checked against `layouts`.
    pub wizard_pose_choices: Vec<PoseChoiceDto>,
    /// Whether the cutter chose "Best Color": the file says so, or it holds poses of the color
    /// wizard.
    pub wizard_best_color: bool,
    /// The Crystal Axis settings of the plan (schema version 5): the plan's rule, the rules and
    /// Reasons of single designs, and every stone choice the file carries (the version 4 pose
    /// choices as well). Plans that never used the axis have the default.
    pub overrides: PlanSettingsOverrides,
    /// The plan's rule and the rules of its designs as the layouts were planned with, when the
    /// file says they differ from `overrides` (`[axis.planned]`); `None` when they are the same.
    pub planned_rules: Option<PlanSettingsOverrides>,
}

impl LoadedPlan {
    /// The one-line description of the plan for the saved list, as [`plan_summary`] reads it
    /// from the text.
    #[must_use]
    pub fn summary(&self) -> String {
        self.facts().summary()
    }

    /// What a list says of the plan.
    #[must_use]
    pub fn facts(&self) -> PlanFacts {
        PlanFacts {
            base: base_word(&self.model.base).to_string(),
            material: self.material_name.clone(),
            layouts: self.layouts.len(),
        }
    }
}

/// What a list says of a plan: the word of its rough, its material and how many layouts it holds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlanFacts {
    /// The word of the rough's base ("pebble").
    pub base: String,
    /// The material's name.
    pub material: String,
    /// The number of saved layouts.
    pub layouts: usize,
}

impl PlanFacts {
    /// The facts of a plan text; `None` for a text that is no plan. Parses the whole text.
    #[must_use]
    pub fn of_text(payload: &str) -> Option<Self> {
        let summary = toml::from_str::<SummaryDto>(payload).ok()?;
        Some(Self {
            base: summary.rough.base,
            material: summary.rough.material,
            layouts: summary.layouts.len(),
        })
    }

    /// The one-line description.
    #[must_use]
    pub fn summary(&self) -> String {
        summary_text(&self.base, &self.material, self.layouts)
    }
}

/// "Pebble · Aquamarine · 3 layouts" from the word of the base, the material and the number of
/// layouts.
fn summary_text(base: &str, material: &str, layouts: usize) -> String {
    let mut letters = base.trim().chars();
    let base: String = letters
        .next()
        .map_or_default(|first| first.to_uppercase().chain(letters).collect());
    format!(
        "{base} · {} · {layouts} layout{}",
        material.trim(),
        if layouts == 1 { "" } else { "s" }
    )
}

/// The text of a plan document, with every array on one line: a mesh at the size limit fits the
/// byte limit.
fn document_text(document: &SavedPlanDto) -> Result<String, String> {
    toml::to_string(document).map_err(|error| format!("Could not write the plan: {error}"))
}

/// `value` rounded to `digits` significant digits (through its decimal text, so the
/// result is the same on every platform).
#[must_use]
pub fn round_significant(value: f64, digits: usize) -> f64 {
    if !value.is_finite() {
        return value;
    }
    format!("{value:.precision$e}", precision = digits.saturating_sub(1))
        .parse()
        .unwrap_or(value)
}

/// The `[L/W, H/W, V/W^3]` fingerprint of a design's extents, to 9 significant digits.
/// All zero when the extents cannot give one.
#[must_use]
pub fn compute_fingerprint(extents: &SolidExtents) -> [f64; 3] {
    let width = extents.width_caliper.min(extents.length_caliper);
    let length = extents.width_caliper.max(extents.length_caliper);
    if !width.is_finite() || width <= 0.0 {
        return [0.0; 3];
    }
    let ratios = [
        length / width,
        extents.height / width,
        extents.volume / (width * width * width),
    ];
    if ratios.iter().all(|ratio| ratio.is_finite()) {
        ratios.map(|ratio| round_significant(ratio, FINGERPRINT_DIGITS))
    } else {
        [0.0; 3]
    }
}

/// The shape a plan stores for a design measured as `extents`: the ratio fingerprint, the
/// width in model units and the measuring rule version.
///
/// The width is kept because the ratios cannot tell a design drawn twice as large; it is
/// rounded to the same 9 significant digits. All unknown when the extents cannot give a
/// fingerprint.
#[must_use]
pub fn design_shape(extents: &SolidExtents) -> DesignShape {
    let fingerprint = compute_fingerprint(extents);
    if fingerprint
        .iter()
        .all(|ratio| ratio.abs() < f64::MIN_POSITIVE)
    {
        return DesignShape::default();
    }
    DesignShape {
        fingerprint,
        width_caliper: Some(round_significant(
            extents.width_caliper.min(extents.length_caliper),
            FINGERPRINT_DIGITS,
        )),
        extents_version: SOLID_EXTENTS_VERSION,
    }
}

/// The byte offset of the first table header line: everything before it holds the
/// top-level keys.
fn header_end(text: &str) -> usize {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') {
            return offset;
        }
        offset += line.len();
    }
    text.len()
}

/// The message for a TOML error, with the line it occurred on.
fn parse_error_text(error: &toml::de::Error, text: &str) -> String {
    let line = error
        .span()
        .and_then(|span| text.get(..span.start))
        .map(|before| before.bytes().filter(|byte| *byte == b'\n').count() + 1);
    line.map_or_else(
        || error.message().to_string(),
        |line| format!("{} (line {line})", error.message()),
    )
}

/// Reads `format` and `version`. The top-level keys precede every table, so the part
/// of the file before the first table header is tried first; that keeps the header
/// readable when the rest of the file is truncated or broken.
fn read_header(text: &str) -> Result<HeaderDto, String> {
    if let Some(prefix) = text.get(..header_end(text))
        && let Ok(header) = toml::from_str::<HeaderDto>(prefix)
    {
        return Ok(header);
    }
    toml::from_str::<HeaderDto>(text).map_err(|e| {
        format!(
            "This is not a rough plan file: {}",
            parse_error_text(&e, text)
        )
    })
}

/// Judges the header of a plan file and returns its schema version.
///
/// # Errors
///
/// Returns a message for a file that is not a rough plan, has no version, or was made
/// by a newer Pleochroma.
pub fn check_header(text: &str) -> Result<u32, String> {
    let header = read_header(text)?;
    match header.format.as_deref() {
        Some(ROUGH_PLAN_FORMAT | LEGACY_ROUGH_PLAN_FORMAT) => {}
        Some(other) => {
            return Err(format!(
                "This is not a Pleochroma rough plan: its format is '{other}', expected '{ROUGH_PLAN_FORMAT}'."
            ));
        }
        None => {
            return Err(
                "This is not a Pleochroma rough plan: the 'format' key is missing.".to_string(),
            );
        }
    }
    match header.version {
        Some(version) if version > i64::from(CURRENT_SCHEMA_VERSION) => Err(format!(
            "This plan was made by a newer Pleochroma (plan version {version}; this one reads up to {CURRENT_SCHEMA_VERSION}). Update Pleochroma to open it."
        )),
        Some(version) if version >= 1 => u32::try_from(version)
            .map_err(|_| format!("The plan's 'version' {version} is invalid.")),
        Some(version) => Err(format!(
            "The plan's 'version' must be at least 1, found {version}."
        )),
        None => Err("The plan's 'version' key is missing.".to_string()),
    }
}

/// The schema version in the header of `text`, if it has a readable one. This is what a
/// stored plan's `payload_version` records.
#[must_use]
pub fn payload_version_of(text: &str) -> Option<u32> {
    read_header(text)
        .ok()?
        .version
        .and_then(|version| u32::try_from(version).ok())
}

/// Brings the text of a plan written with schema `version` up to the current schema.
///
/// Each older version lacks the tables of the versions after it, so its text reads as it is:
/// version 5 lacks the inclusions of a block, cylinder or pebble, version 4 also the
/// `rough.orientation` and `axis` tables, version 3 also the `colour` and `pose_choices` tables,
/// version 2 also the `rough.inclusions` of a mesh, and version 1 also `rough.mesh`. A later
/// format change adds an arm here that rewrites the older text, so the DTOs describe only the
/// newest schema.
fn migrate(text: &str, version: u32) -> Result<Cow<'_, str>, String> {
    match version {
        BASE_SCHEMA_VERSION
        | MESH_SCHEMA_VERSION
        | INCLUSION_SCHEMA_VERSION
        | COLOUR_SCHEMA_VERSION
        | CRYSTAL_AXIS_SCHEMA_VERSION
        | ANALYTIC_INCLUSION_SCHEMA_VERSION
        | LOCKED_TAIL_SCHEMA_VERSION => Ok(Cow::Borrowed(text)),
        older => Err(format!(
            "This build cannot bring a version {older} plan up to version {CURRENT_SCHEMA_VERSION}."
        )),
    }
}

/// Fails when the document is bigger than a plan can be, before anything is converted or
/// looked up.
fn check_limits(dto: &SavedPlanDto) -> Result<(), String> {
    if dto.version < LOCKED_TAIL_SCHEMA_VERSION
        && dto
            .layouts
            .iter()
            .any(|layout| !layout.locked_tail.is_empty())
    {
        return Err(format!(
            "layouts.locked_tail needs plan version {LOCKED_TAIL_SCHEMA_VERSION}."
        ));
    }
    if dto.name.chars().count() > MAX_NAME_CHARS {
        return Err(format!(
            "name is longer than {MAX_NAME_CHARS} characters ({})",
            dto.name.chars().count()
        ));
    }
    if dto.layouts.len() > MAX_LAYOUTS {
        return Err(format!(
            "layouts lists {} layouts; a plan holds at most {MAX_LAYOUTS}",
            dto.layouts.len()
        ));
    }
    Ok(())
}

/// Converts and cross-checks the layouts, rejects a rank used twice and orders them by
/// rank (best first), whatever order the file listed them in.
fn layouts_from_dto(
    dtos: &[SavedLayoutDto],
    frame: &RoughFrame,
) -> Result<Vec<RoughLayout>, String> {
    let mut ranked = Vec::with_capacity(dtos.len());
    let mut seen = BTreeSet::new();
    for (i, dto) in dtos.iter().enumerate() {
        let path = format!("layouts[{i}]");
        let layout = layout_from_dto(dto, &path)?;
        check_layout(&layout, frame, &path)?;
        if !seen.insert(dto.rank) {
            return Err(format!(
                "{path}.rank {} appears twice; every layout needs its own rank",
                dto.rank
            ));
        }
        ranked.push((dto.rank, layout));
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    Ok(ranked.into_iter().map(|(_, layout)| layout).collect())
}

/// Fails when a stone names a design the plan does not list, or the plan lists a design
/// no stone uses.
fn check_design_use(designs: &[SavedDesignDto], layouts: &[RoughLayout]) -> Result<(), String> {
    let known: BTreeSet<i64> = designs.iter().map(|design| design.entry_id).collect();
    let mut used = BTreeSet::new();
    for (i, layout) in layouts.iter().enumerate() {
        for (j, stone) in layout.stones.iter().enumerate() {
            if !known.contains(&stone.entry_id) {
                return Err(format!(
                    "layouts[{i}].stones[{j}].entry_id {} has no entry in designs",
                    stone.entry_id
                ));
            }
            used.insert(stone.entry_id);
        }
    }
    match designs
        .iter()
        .enumerate()
        .find(|(_, design)| !used.contains(&design.entry_id))
    {
        Some((i, design)) => Err(format!(
            "designs[{i}].entry_id {} is not used by any stone",
            design.entry_id
        )),
        None => Ok(()),
    }
}

fn check_layout_caps(layouts: &[RoughLayout], settings: &PlanSettings) -> Result<(), String> {
    let caps = settings.caps();
    for (index, layout) in layouts.iter().enumerate() {
        let count = layout.stones.len();
        // The stone count is checked before the designs are collected: a file over the cap
        // is refused without a pass over its stones.
        if count > caps.max_stones {
            return Err(format!(
                "layouts[{index}] has {count} stones, exceeding the plan limit of {}",
                caps.max_stones
            ));
        }
        let distinct = layout
            .stones
            .iter()
            .map(|stone| stone.entry_id)
            .collect::<BTreeSet<_>>();
        if distinct.len() > caps.max_designs {
            return Err(format!(
                "layouts[{index}] uses {} designs, exceeding the plan limit of {}",
                distinct.len(),
                caps.max_designs,
            ));
        }
    }
    Ok(())
}

/// Checks and converts a parsed document; `version` is the one its header declared.
fn plan_from_dto(dto: SavedPlanDto, version: u32) -> Result<LoadedPlan, String> {
    check_limits(&dto)?;
    if version < MESH_SCHEMA_VERSION && dto.rough.mesh.is_some() {
        return Err(format!(
            "rough.mesh needs plan version {MESH_SCHEMA_VERSION}; this plan declares version {version}."
        ));
    }
    if version < INCLUSION_SCHEMA_VERSION && !dto.rough.inclusions.is_empty() {
        return Err(format!(
            "rough.inclusions needs plan version {INCLUSION_SCHEMA_VERSION}; this plan declares version {version}."
        ));
    }
    // A block, cylinder or pebble with inclusions needs version 6; an older build would drop
    // them silently.
    if version < ANALYTIC_INCLUSION_SCHEMA_VERSION
        && dto.rough.analytic_inclusions()
        && !dto.rough.base.trim().eq_ignore_ascii_case("hull")
    {
        return Err(format!(
            "rough.inclusions of a {} needs plan version {ANALYTIC_INCLUSION_SCHEMA_VERSION}; this plan declares version {version}.",
            dto.rough.base.trim().to_lowercase()
        ));
    }
    let model = rough_from_dto(&dto.rough)?;
    if dto.rough.source_frame.is_some() && !matches!(model.base, RoughBase::Hull { .. }) {
        return Err("rough.source_frame belongs to an imported hull or mesh".into());
    }
    let measure = model.measure().map_err(|e| format!("rough: {e}"))?;
    let (material_name, specific_gravity, weighed_ct) = material_from_dto(&dto.rough)?;
    let settings = settings_from_dto(&dto.settings, specific_gravity)?;
    let candidate_source = candidate_source_from_dto(&dto.settings)?;
    check_designs(&dto.designs)?;
    let frame = RoughFrame {
        specific_gravity,
        volume_mm3: measure.volume_mm3,
        bbox_mm: model.base.bounding_box_extents(),
    };
    let layouts = layouts_from_dto(&dto.layouts, &frame)?;
    if version >= LOCKED_TAIL_SCHEMA_VERSION {
        check_layout_caps(&layouts, &settings)?;
    }
    check_design_use(&dto.designs, &layouts)?;
    check_axis_version(version, dto.rough.orientation.is_some(), dto.axis.is_some())?;
    let axis_stones = dto.axis.as_ref().map_or(&[][..], |axis| &axis.stones[..]);
    check_sections(
        version,
        dto.colour.as_ref(),
        &dto.pose_choices,
        &dto.wizard_pose_choices,
        axis_stones,
        &layouts,
    )?;
    let overrides = overrides_from_dtos(dto.axis.as_ref(), &dto.pose_choices)?;
    let planned_rules = planned_from_dto(dto.axis.as_ref())?;
    Ok(LoadedPlan {
        version,
        name: dto.name,
        created_at: dto.created_at,
        library_id: dto.library_id,
        model,
        material_name,
        weighed_ct,
        settings,
        candidate_source,
        designs: dto.designs,
        layouts,
        source_frame: super::hull_base::source_frame(dto.rough.source_frame)?,
        colour: dto.colour,
        pose_choices: dto.pose_choices,
        wizard_best_color: dto.wizard_best_color || !dto.wizard_pose_choices.is_empty(),
        wizard_pose_choices: dto.wizard_pose_choices,
        overrides,
        planned_rules,
    })
}

/// Parses and validates the text of a plan file.
///
/// # Errors
///
/// Returns a message naming the problem: a wrong format, a newer version, a missing
/// field, or the path of the first field that is not a valid number, name or pose, or
/// that contradicts the figures it follows from.
pub fn parse_and_validate_plan(text: &str) -> Result<LoadedPlan, String> {
    if text.len() > MAX_PAYLOAD_BYTES {
        return Err(format!(
            "The file is too large to be a rough plan ({} bytes).",
            text.len()
        ));
    }
    let version = check_header(text)?;
    let body = migrate(text, version)?;
    let dto: SavedPlanDto = toml::from_str(&body).map_err(|e| {
        format!(
            "The rough plan is incomplete or malformed: {}",
            parse_error_text(&e, &body)
        )
    })?;
    plan_from_dto(dto, version)
}

/// The one-line description of a stored plan for the saved list ("Pebble · Aquamarine
/// · 3 layouts"); "Saved plan" when the payload cannot be read.
#[must_use]
pub fn plan_summary(payload: &str) -> String {
    PlanFacts::of_text(payload).map_or_else(|| "Saved plan".to_string(), |facts| facts.summary())
}

/// Where the value of the root `name` key stands in `payload`.
fn root_name_span(payload: &str) -> Result<Range<usize>, String> {
    #[derive(serde::Deserialize)]
    struct RootName {
        name: toml::Spanned<String>,
    }

    let root: RootName = toml::from_str(payload)
        .map_err(|error| format!("The plan name could not be located: {}", error.message()))?;
    Ok(root.name.span())
}

/// Whether two plan texts are the same apart from the name of the plan.
///
/// Equal texts are not parsed. A text whose name cannot be located is never the same as
/// another one.
#[must_use]
pub fn differ_only_in_name(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (Ok(first), Ok(second)) = (root_name_span(a), root_name_span(b)) else {
        return false;
    };
    a.get(..first.start) == b.get(..second.start) && a.get(first.end..) == b.get(second.end..)
}

/// Changes only the root name value and verifies the resulting document.
///
/// # Errors
///
/// Returns a message when the payload is too large, its name cannot be located, or the
/// renamed document does not pass the loader.
pub fn checked_payload_with_name(payload: &str, name: &str) -> Result<String, String> {
    if payload.len() > MAX_PAYLOAD_BYTES {
        return Err("The file is too large to be a rough plan.".to_string());
    }
    let span = root_name_span(payload)?;
    let quoted = toml::Value::String(name.to_string()).to_string();
    let patched = format!("{}{quoted}{}", &payload[..span.start], &payload[span.end..]);
    parse_and_validate_plan(&patched)?;
    Ok(patched)
}

#[cfg(test)]
mod written_tests;

#[cfg(test)]
mod rename_tests {
    use super::*;
    use crate::rough_plan::saved::fixtures::{plain_block, write};

    #[test]
    fn two_texts_that_differ_only_in_the_name_are_the_same_plan() {
        use crate::rough_plan::saved::fixtures::sample_layout;

        let text = write(&plain_block(), &[sample_layout()]);
        let renamed =
            checked_payload_with_name(&text, "Émeraude \"bleue\"").expect("valid rename");
        let other_kerf = renamed.replacen("kerf_mm = 0.3", "kerf_mm = 0.4", 1);
        assert_ne!(other_kerf, renamed, "the fixture has the kerf to change");
        let shifted = format!("x = 1\n{renamed}");
        for (row, (a, b, same)) in [
            (text.as_str(), text.as_str(), true),
            ("junk", "junk", true),
            (text.as_str(), renamed.as_str(), true),
            (renamed.as_str(), text.as_str(), true),
            (text.as_str(), other_kerf.as_str(), false),
            (text.as_str(), shifted.as_str(), false),
            (text.as_str(), "junk", false),
            ("junk", text.as_str(), false),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(differ_only_in_name(a, b), same, "row {row}");
        }
    }

    #[test]
    fn renaming_uses_the_root_value_span_and_preserves_opaque_text() {
        let opaque = "future = \"\"\"\nname = \"fake\"\n\"\"\"\n";
        let original = write(&plain_block(), &[]);
        let name = "Émeraude \"bleue\"";
        let text = format!("{opaque}{original}");
        let renamed = checked_payload_with_name(&text, name).expect("valid rename");
        let quoted = toml::Value::String(name.to_string()).to_string();
        let expected = text.replacen("\"Test plan\"", &quoted, 1);
        assert_eq!(renamed, expected);
        assert_eq!(
            parse_and_validate_plan(&renamed).expect("valid plan").name,
            name
        );
    }

    #[test]
    fn a_longer_name_cannot_push_a_readable_plan_past_the_file_limit() {
        let mut text = write(&plain_block(), &[]);
        text.push_str("\n#");
        text.push_str(&" ".repeat(MAX_PAYLOAD_BYTES - text.len()));
        assert!(parse_and_validate_plan(&text).is_ok());
        let error = checked_payload_with_name(&text, "Émeraude very large")
            .expect_err("renamed file exceeds the byte limit");
        assert!(error.contains("too large"), "{error}");
    }
}
