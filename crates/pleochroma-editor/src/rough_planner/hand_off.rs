//! "Open in Editor" for the Rough Planner.
//!
//! How a design row's stone is picked, where its piece of rough, its real width and its
//! Crystal Axis come from, and the single undoable edit both front ends apply to the design.
//!
//! The row's stone is picked ([`pick_stone`]: the first stone of the design in its result,
//! in the effective layout the view draws) and placed ([`resolve_target`]: the design's
//! placement and width from the library, the pose the cutter chose), the sawn piece of
//! rough it comes from becomes a preform in the design's frame ([`planned_preform`]), and
//! [`planned_stone_edits`] gives the width, the preform, the stone's TRUE crystal
//! orientation and the rule it was planned under as one list of edits. [`opened_text`] is
//! the success toast. The color material of a plan with a stored rough color is a
//! desktop-only extra added beside these edits.
//!
//! Everything here is plain data in, plain data out: no window, no database, no clock.

use crate::{EditorSession, crystal_axis::has_crystal_axis, stone_look::effects_edit};
use glam::DVec3;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    CrystalAxisPlan, CrystalOrientation, Design, Edit, EditError, History, PlanRuleOrigin,
    PreformSpec, StoneRenderEffects,
    rough_plan::{
        DesignPlacement, PlacedStone, RoughLayout, RoughModel,
        fit::StonePose,
        orientation::{
            PlanSettingsOverrides, ResolveContext, RuleChoice, StoneChoice,
            stone_orientation_in_stone_frame,
        },
        pose_variant, stone_preform_planes,
    },
};
use std::collections::{BTreeMap, BTreeSet};

use super::{
    library_link::label_prefix,
    results::{design_name, group_order},
};

/// A planned stone to open in the editor: what the editor needs to know to apply it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedStone {
    /// The library entry of the stone's design.
    pub entry_id: i64,
    /// The design's title, for the toast.
    pub title: String,
    /// The piece of rough as the design's preform (`None`: the width only).
    pub preform: Option<PreformSpec>,
    /// The stone's real width, the girdle width, in mm.
    pub girdle_mm: f64,
    /// The stone's TRUE crystal orientation in the design's own frame (the rough's orientation
    /// carried through the stone's actual pose), written as the design's Crystal Axis with the
    /// override on, in the same undo step. `None` (an Unknown rough orientation) writes nothing.
    pub orientation: Option<CrystalOrientation>,
    /// The orientation rule the stone was planned under (the plan's, the design's or the
    /// material's default, with the Reason of an override), kept on the design for the cutting
    /// sheet. Written with `orientation`; `None` leaves the design without a record.
    pub axis_plan: Option<CrystalAxisPlan>,
    /// The result the stone is in, from 1 (for the toast).
    pub result_number: usize,
    /// The stone's place in the result, from 1 (for the toast).
    pub stone_number: usize,
}

/// The edits that give `design` the planned `stone`: width, preform, axis and rule record.
///
/// The girdle width when positive, finite and changed; the preform when changed, with the
/// preform's vertical offset reset to `0` when a preform is given and the design has one;
/// then the stone's crystal orientation and its rule record as [`orientation_edit`] and
/// [`plan_edit`] give them.
///
/// A stone with no orientation (an Unknown rough) gets neither an axis edit nor a rule
/// record. An empty design is edited all the same: width and preform need no tiers. The
/// material of the design is never touched.
#[must_use]
pub fn planned_stone_edits(design: &Design, stone: &PlannedStone) -> Vec<Edit> {
    let mut edits = Vec::new();
    let width = Some(stone.girdle_mm).filter(|width| width.is_finite() && *width > 0.0);
    if width.is_some() && width.map(f64::to_bits) != design.girdle_diameter_mm.map(f64::to_bits) {
        edits.push(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: width,
        });
    }
    if let Some(preform) = &stone.preform {
        if *preform != design.preform {
            edits.push(Edit::SetPreform {
                preform: preform.clone(),
            });
        }
        if design.preform_y_offset != 0.0 {
            edits.push(Edit::SetPreformYOffset { y_offset: 0.0 });
        }
    }
    edits.extend(orientation_edit(design, stone.orientation.as_ref()));
    edits.extend(plan_edit(
        design,
        stone.orientation.as_ref(),
        stone.axis_plan.as_ref(),
    ));
    edits
}

/// The one edit that gives `design` the planned `stone`.
///
/// It is tried first on a session over a copy of the design, so it is refused here exactly
/// when applying it would be. `None` when the design is already as planned.
///
/// # Errors
///
/// The refusal of the design: the caller then changes nothing and replaces no document.
pub fn staged_edit(design: &Design, stone: &PlannedStone) -> Result<Option<Edit>, EditError> {
    let mut edits = planned_stone_edits(design, stone);
    let edit = match edits.len() {
        0 => return Ok(None),
        1 => edits.remove(0),
        _ => Edit::Batch(edits),
    };
    EditorSession::with_history(design.clone(), History::new()).apply(edit.clone())?;
    Ok(Some(edit))
}

/// The edit that gives `design` the rule record `plan` of a stone that arrives with `orientation`.
///
/// Clears an older record when there is none. `None` without an orientation (nothing about the
/// axis is written then), and when the design already holds exactly this record.
#[must_use]
pub fn plan_edit(
    design: &Design,
    orientation: Option<&CrystalOrientation>,
    plan: Option<&CrystalAxisPlan>,
) -> Option<Edit> {
    orientation?;
    let plan = plan.filter(|plan| !plan.is_blank()).cloned();
    (design.crystal_axis_plan != plan).then_some(Edit::SetCrystalAxisPlan { plan })
}

/// The edit that gives `design` the stone's crystal `orientation` as its own Crystal Axis.
///
/// The override on, the tilt, the azimuth and (when there is one) the Second Axis turn, every
/// other render effect kept. Rounded to six decimals like every stored effect, so a value read
/// back from the file compares equal. `None` without an orientation, and when the design has
/// exactly these effects already.
#[must_use]
pub fn orientation_edit(design: &Design, orientation: Option<&CrystalOrientation>) -> Option<Edit> {
    let orientation = orientation?;
    let round6 = |value: f64| (value * 1e6).round() / 1e6;
    effects_edit(
        design,
        StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_tilt_deg: round6(orientation.axis.tilt_deg()),
            c_axis_azimuth_deg: round6(orientation.axis.azimuth_deg()),
            c_axis_second_azimuth_deg: orientation.second_turn_deg.map(round6),
            ..design.render_effects
        },
    )
}

/// The toast that says what was applied: the preform from the rough (when there is one), the
/// width, and the color material (when there is one).
#[must_use]
pub fn opened_text(stone: &PlannedStone, color_name: Option<&str>) -> String {
    let applied = match (stone.preform.is_some(), color_name) {
        (true, _) => format!("preform from the rough, width {:.2} mm", stone.girdle_mm),
        (false, Some(_)) => format!("width {:.2} mm", stone.girdle_mm),
        (false, None) => format!("width {:.2} mm only", stone.girdle_mm),
    };
    let color = color_name.map_or_else(String::new, |name| format!(", color '{name}'"));
    format!(
        "Opened '{}' as stone {} of layout #{}: {applied}{color}",
        stone.title, stone.stone_number, stone.result_number
    )
}

/// The stone a design row names: the first stone of that design in the result.
#[derive(Debug, Clone, PartialEq)]
pub struct PickedStone {
    /// The result's place in the shown results, from 0.
    pub layout_index: u32,
    /// The stone's place in the result, from 0.
    pub stone_index: usize,
    /// The library entry to open: the design's own, or the one a design matched by title
    /// resolved to.
    pub entry_id: i64,
    /// The design's title as the result card shows it.
    pub title: String,
    /// The name of the saved plan the results are; `None` for results that are not saved.
    pub plan_name: Option<String>,
    /// Whether the design is not the one that was planned (changed since the plan was saved, or
    /// found again by its title), so the result view scales it to the width the plan recorded
    /// and the stone is placed the same way.
    pub rescale: bool,
    /// The result's EFFECTIVE layout (a copy): the poses in it are the real ones (the cutter's
    /// own pose in the planner wins over the color wizard's stored choice).
    pub layout: RoughLayout,
    /// The Reason the cutter gave for the stone; empty when none.
    pub stone_reason: String,
    /// The rules the plan was made with (the plan's, and those of its designs), for the rule
    /// record the hand-off stores on the design.
    pub rules: PlanSettingsOverrides,
}

/// What picking a stone reads of the planner's state.
pub struct PickView<'a> {
    /// The shown result layouts, in rank order.
    pub layouts: &'a [RoughLayout],
    /// Design titles by entry id.
    pub titles: &'a BTreeMap<i64, String>,
    /// The rules the plan was made with.
    pub plan_overrides: &'a PlanSettingsOverrides,
    /// The cutter's stone choices, as they are now.
    pub overrides: &'a PlanSettingsOverrides,
    /// The color wizard's stored pose choices by `(layout, stone)`.
    pub wizard: &'a BTreeMap<(u32, u32), u8>,
    /// The name of the saved plan the results are; `None` for results that are not saved.
    pub plan_name: Option<&'a str>,
    /// The local entry id of every planned design that still exists in the library, by the
    /// entry id the layout uses (a design matched by title maps to the entry it resolved to).
    pub local_ids: &'a BTreeMap<i64, i64>,
    /// The planned designs that are not the ones the plan was made with (changed since, or
    /// found again under their title), whose stones are rescaled.
    pub rescaled: &'a BTreeSet<i64>,
}

/// The first stone of design group `group` of result `result` of the shown results, or `None`
/// when the result or the group does not exist.
#[must_use]
pub fn pick_stone(view: &PickView<'_>, result: usize, group: usize) -> Option<PickedStone> {
    let planned = view.layouts.get(result)?;
    let (planned_id, _) = *group_order(planned).get(group)?;
    let stone_index = planned
        .stones
        .iter()
        .position(|stone| stone.entry_id == planned_id)?;
    let layout_index = u32::try_from(result).ok()?;
    // The stone's real pose, by the one rule of the view: the cutter's own setup in the
    // planner (a box pose, a free pose, a re-fit), else the color wizard's stored choice.
    let layout = effective_layout(planned, result, view.overrides, view.wizard);
    let choice = u32::try_from(stone_index)
        .ok()
        .and_then(|index| view.overrides.stone_choice(layout_index, index))
        .cloned();
    Some(PickedStone {
        layout_index,
        stone_index,
        entry_id: *view.local_ids.get(&planned_id)?,
        title: design_name(view.titles, planned_id),
        plan_name: view.plan_name.map(str::to_owned),
        rescale: view.rescaled.contains(&planned_id),
        layout,
        stone_reason: choice.map_or_else(String::new, |choice| choice.reason),
        rules: view.plan_overrides.clone(),
    })
}

/// What the planner knows about the design of a planned stone: where it sits in the planner's
/// caliper frame and how wide it is, read from the library.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesignInfo {
    /// The caliper turn and centring.
    pub placement: DesignPlacement,
    /// The design's rotating-caliper width, model units: what the editor's girdle width is a
    /// measurement of, so the stone's real width in the editor is this times the pose's
    /// millimetres per unit.
    pub width_units: f64,
}

/// A picked stone with what both planner actions need of it: its design's placement and widths
/// from the library, and its pose.
#[derive(Debug, Clone, PartialEq)]
pub struct StoneTarget {
    /// The stone.
    pub picked: PickedStone,
    /// The design's placement and widths.
    pub info: DesignInfo,
    /// The stone's pose: the one the cutter chose, at the scale the stone is drawn with.
    pub pose: StonePose,
}

impl StoneTarget {
    /// The stone's record in the layout.
    #[must_use]
    pub fn stone(&self) -> Option<&PlacedStone> {
        self.picked.layout.stones.get(self.picked.stone_index)
    }

    /// The stone's real width in millimetres, the editor's girdle width: the design's
    /// caliper width (what the girdle width is a measurement of) at the pose's scale.
    #[must_use]
    pub const fn girdle_mm(&self) -> f64 {
        self.info.width_units * self.pose.mm_per_unit
    }
}

/// The place and scale a stone without a usable record falls back to (the identity).
const fn identity_pose() -> StonePose {
    StonePose {
        center_mm: [0.0; 3],
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        mm_per_unit: 1.0,
    }
}

/// The recorded width of `stone` in mm along its X axis, when its pose axis is one of the
/// rough's (a box-model stone); `None` for a pose turned off the axes.
fn recorded_width_mm(stone: &PlacedStone) -> Option<f64> {
    let direction = stone.pose.axes[0];
    let index = (0..3).find(|&i| {
        direction[i].abs() > 0.5
            && direction
                .iter()
                .enumerate()
                .all(|(j, component)| j == i || component.abs() < 1e-6)
    })?;
    let width = stone.stone_size_mm[index];
    (width.is_finite() && width > 0.0).then_some(width)
}

/// The pose of `stone` rescaled so a design of caliper width `width_units` model units is as
/// wide as the plan recorded.
///
/// The second value tells whether the scale was changed; a pose or mesh without a usable width
/// keeps the plan's scale. ("Open in Editor" places a changed design the same way.)
#[must_use]
pub fn rescaled_pose(stone: &PlacedStone, width_units: f64) -> (StonePose, bool) {
    let mut pose = stone.pose;
    match recorded_width_mm(stone) {
        Some(width_mm) if width_units.is_finite() && width_units > 0.0 => {
            pose.mm_per_unit = width_mm / width_units;
            (pose, true)
        }
        _ => (pose, false),
    }
}

/// The pose of the stone `picked` names for a design of caliper width `width_units`.
///
/// Its pose in the picked layout, rescaled to the recorded width when the design is not the
/// one the plan was made with (`picked.rescale`).
#[must_use]
pub fn stone_pose_for(picked: &PickedStone, width_units: f64) -> StonePose {
    let Some(stone) = picked.layout.stones.get(picked.stone_index) else {
        return identity_pose();
    };
    if picked.rescale {
        rescaled_pose(stone, width_units).0
    } else {
        stone.pose
    }
}

/// The stone's target: the picked stone (its layout stone rescaled when the design is not the
/// one planned) and the design's placement and width.
#[must_use]
pub fn resolve_target(mut picked: PickedStone, info: DesignInfo) -> StoneTarget {
    let pose = stone_pose_for(&picked, info.width_units);
    if picked.rescale
        && let Some(stone) = picked.layout.stones.get_mut(picked.stone_index)
    {
        stone.pose = pose;
    }
    StoneTarget { picked, info, pose }
}

/// The pose the color wizard stored for stone `stone_index` of layout `layout_index`, or the
/// stone's own pose when none is stored.
fn wizard_pose(
    choices: &BTreeMap<(u32, u32), u8>,
    layout_index: u32,
    stone_index: u32,
    stone: &PlacedStone,
) -> StonePose {
    choices
        .get(&(layout_index, stone_index))
        .and_then(|&index| pose_variant(&stone.pose, index))
        .unwrap_or(stone.pose)
}

/// `layout` with the box poses and free poses the cutter chose for result `result` applied to
/// its stones, as the 3D view and the thumbnails draw it. A layout nothing was chosen for is
/// returned as it is.
#[must_use]
pub fn posed_layout(
    layout: &RoughLayout,
    result: usize,
    choices: &PlanSettingsOverrides,
) -> RoughLayout {
    // The pose of an exact fit is part of its layout (a stone turned by hand is baked in).
    let Ok(result) = u32::try_from(result) else {
        return layout.clone();
    };
    let mut posed = layout.clone();
    for (index, stone) in posed.stones.iter_mut().enumerate() {
        if layout.exact_fit && index == 0 {
            continue;
        }
        let choice = u32::try_from(index)
            .ok()
            .and_then(|stone_index| choices.stone_choice(result, stone_index));
        if let Some(choice) = choice {
            stone.pose = choice.pose_for(&stone.pose);
        }
    }
    posed
}

/// THE effective layout of result `result`: every stone in the pose it is really cut in.
///
/// One rule for drawing, scoring the colors, adopting a stone's color in the editor and the
/// metrics: a pose the cutter chose in the planner (`planner`: a box pose, a free pose, a re-fit)
/// wins; a stone the planner chose nothing for takes the pose the color wizard stored for it
/// (`wizard`); every other stone keeps the pose the planner gave it. The layouts of the result
/// are never posed a second time: whatever reads the returned layout reads the final poses.
#[must_use]
pub fn effective_layout(
    layout: &RoughLayout,
    result: usize,
    planner: &PlanSettingsOverrides,
    wizard: &BTreeMap<(u32, u32), u8>,
) -> RoughLayout {
    let Ok(layout_index) = u32::try_from(result) else {
        return layout.clone();
    };
    let mut posed = posed_layout(layout, result, planner);
    for (index, stone) in posed.stones.iter_mut().enumerate() {
        let Ok(stone_index) = u32::try_from(index) else {
            continue;
        };
        let planner_owns = planner
            .stone_choice(layout_index, stone_index)
            .is_some_and(StoneChoice::is_overridden);
        if !planner_owns {
            stone.pose = wizard_pose(wizard, layout_index, stone_index, stone);
        }
    }
    posed
}

/// The crystal orientation of the rough the shown results were planned for.
///
/// `None` while it is Unknown, for an isotropic material (nothing to orient: the design must
/// not gain a `[render_effects]` table), and for a material that cannot be resolved.
#[must_use]
pub fn rough_orientation(
    model: Option<&RoughModel>,
    material: Option<&GemMaterial>,
) -> Option<CrystalOrientation> {
    if !has_crystal_axis(material?) {
        return None;
    }
    model?.orientation
}

/// The stone's TRUE crystal orientation in its design's own frame.
///
/// The rough's orientation carried through the pose the cutter chose, at the scale and
/// placement the stone really has (`stone_orientation_in_stone_frame`), never the rule's
/// target. `None` for an Unknown rough orientation, so such a hand-off writes nothing.
#[must_use]
pub fn stone_axis(
    rough: Option<&CrystalOrientation>,
    target: &StoneTarget,
) -> Option<CrystalOrientation> {
    stone_orientation_in_stone_frame(rough?, &target.pose, &target.info.placement)
}

/// The rule the stone was planned under, for its design file.
///
/// The rule it was cut under (its design's own, else the plan's, else the material's default;
/// none when the cutter ignored the axis), where that rule came from, and the cutter's Reason
/// (the stone's, else the design's, else the plan's). `None` for an Unknown rough orientation
/// and when there is nothing to record.
#[must_use]
pub fn plan_record(
    rough: Option<&CrystalOrientation>,
    material: &GemMaterial,
    target: &StoneTarget,
) -> Option<CrystalAxisPlan> {
    let rough = rough?;
    let rules = &target.picked.rules;
    // Rules are keyed by the design the plan was made with, not by the entry it resolved to.
    let planned_id = target.stone()?.entry_id;
    let placements = BTreeMap::new();
    let ctx = ResolveContext {
        rough: Some(*rough),
        material,
        placements: &placements,
    };
    let origin = match rules.designs.get(&planned_id).map(|setting| setting.choice) {
        Some(RuleChoice::Set(_) | RuleChoice::Ignore) => PlanRuleOrigin::Design,
        _ if rules.plan.choice == RuleChoice::Default => PlanRuleOrigin::MaterialDefault,
        _ => PlanRuleOrigin::Plan,
    };
    let stone_reason = Some(target.picked.stone_reason.trim()).filter(|text| !text.is_empty());
    let reason = stone_reason
        .or_else(|| rules.design_reason(planned_id))
        .or_else(|| rules.plan_reason())
        .unwrap_or_default();
    let record = CrystalAxisPlan {
        rule: rules.effective_rule(planned_id, &ctx),
        origin,
        reason: reason.to_owned(),
    };
    (!record.is_blank()).then_some(record)
}

/// Where the preform of an opened stone came from, as the Preform tab shows it.
///
/// `Saved plan "Aqua pebble", layout 3, stone 1` for a stone of a saved plan, `Rough plan,
/// layout 3, stone 1` for one that is not saved.
#[must_use]
pub fn planned_source_label(
    plan_name: Option<&str>,
    result_number: usize,
    stone_number: usize,
) -> String {
    format!(
        "{}, layout {result_number}, stone {stone_number}",
        label_prefix(plan_name)
    )
}

/// The rough's planes `(normal, offset)` in the rough frame, mm, or the message for the
/// window when the shape is not usable.
///
/// # Errors
///
/// The message for a rough whose half-spaces cannot be built.
pub fn rough_halfspaces(model: &RoughModel) -> Result<Vec<(DVec3, f64)>, String> {
    model
        .halfspaces()
        .map_err(|error| format!("The rough's shape is not usable: {error}"))
}

/// Whether the stones were planned in a rough with a mesh of its own: the model the plan was
/// made for, not the one on screen now, which may have been edited since.
#[must_use]
pub fn outline_only_of(plan_model: Option<&RoughModel>) -> bool {
    plan_model.is_some_and(|model| model.mesh().is_some())
}

/// What the preform of a rough whose own mesh the editor's preform cannot carry is called.
///
/// A concave scan or one with inclusions gets the label saying it is the convex outline, so
/// the cutter does not take the notch or the hollow for material.
#[must_use]
pub fn preform_label(label: String, outline_only: bool) -> String {
    if outline_only {
        format!("{label} (convex outline of the rough)")
    } else {
        label
    }
}

/// The piece of rough the stone `target` comes from as a preform in the design's frame.
///
/// The sawn piece box clipped by the rough's planes (`stone_preform_planes`), labelled with
/// where it came from. `None` when the piece is not a closed solid; the design then opens
/// without it.
#[must_use]
pub fn planned_preform(
    halfspaces: &[(DVec3, f64)],
    target: &StoneTarget,
    outline_only: bool,
) -> Option<PreformSpec> {
    let picked = &target.picked;
    let label = preform_label(
        planned_source_label(
            picked.plan_name.as_deref(),
            picked.layout_index as usize + 1,
            picked.stone_index + 1,
        ),
        outline_only,
    );
    let stone = target.stone()?;
    stone_preform_planes(halfspaces, stone, &target.pose, &target.info.placement)
        .and_then(|piece| PreformSpec::from_planes(piece.planes, label))
}

#[cfg(test)]
mod tests;
