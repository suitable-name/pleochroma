//! The authored fields that a flat schedule replacement leaves in place.

use super::ReplacementRefusal;
use pleochroma_cut_core::{
    CrystalAxisPlan, Design, Edit, MaterialSelection, PreformSpec, StoneRenderEffects, TierId,
    design::{ConcaveFrame, ConcaveTier},
    native::RiRangeChoice,
};

pub(super) struct OutsideSchedule<'a> {
    preform: &'a PreformSpec,
    y_offset: f64,
    width: Option<f64>,
    material: &'a MaterialSelection,
    range: RiRangeChoice,
    plan: Option<&'a CrystalAxisPlan>,
    effects: StoneRenderEffects,
    frame: ConcaveFrame,
    tiers: &'a [ConcaveTier],
    ids: &'a [TierId],
}

impl<'a> From<&'a Design> for OutsideSchedule<'a> {
    fn from(design: &'a Design) -> Self {
        Self {
            preform: &design.preform,
            y_offset: design.preform_y_offset,
            width: design.girdle_diameter_mm,
            material: &design.material,
            range: design.ri_range_choice,
            plan: design.crystal_axis_plan.as_ref(),
            effects: design.render_effects,
            frame: design.concave_frame,
            tiers: &design.concave_tiers,
            ids: &design.concave_tier_ids,
        }
    }
}

impl PartialEq for OutsideSchedule<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.preform == other.preform
            && self.y_offset.to_bits() == other.y_offset.to_bits()
            && self.width.map(f64::to_bits) == other.width.map(f64::to_bits)
            && self.material == other.material
            && self.range == other.range
            && self.plan == other.plan
            && self.effects == other.effects
            && self.frame == other.frame
            && self.same_concave(other)
    }
}

impl OutsideSchedule<'_> {
    /// Compare tool inputs directly, including the sign of a zero coordinate.
    fn same_concave(&self, other: &Self) -> bool {
        self.ids == other.ids
            && self.tiers.len() == other.tiers.len()
            && self.tiers.iter().zip(other.tiers).all(|(a, b)| {
                a.name == b.name
                    && a.instructions == b.instructions
                    && a.tool == b.tool
                    && a.motion == b.motion
                    && a.angle_deg.to_bits() == b.angle_deg.to_bits()
                    && a.tool_azimuth_deg.to_bits() == b.tool_azimuth_deg.to_bits()
                    && a.diameter_ratio.to_bits() == b.diameter_ratio.to_bits()
                    && a.tool_angle_deg.map(f64::to_bits) == b.tool_angle_deg.map(f64::to_bits)
                    && a.displacement.map(f64::to_bits) == b.displacement.map(f64::to_bits)
                    && a.indices
                        .iter()
                        .map(|x| x.to_bits())
                        .eq(b.indices.iter().map(|x| x.to_bits()))
            })
    }

    pub(super) fn check_frame(&self, saved: &Self) -> Result<(), ReplacementRefusal> {
        if self.frame != saved.frame {
            return Err(ReplacementRefusal::OtherConcaveFrame);
        }
        Ok(())
    }

    /// Keep the open design's settings while comparing just the two schedules.
    pub(super) fn copy_to(&self, probe: &mut Design) {
        probe.preform.clone_from(self.preform);
        probe.preform_y_offset = self.y_offset;
        probe.girdle_diameter_mm = self.width;
        probe.material.clone_from(self.material);
        probe.ri_range_choice = self.range;
        probe.crystal_axis_plan = self.plan.cloned();
        probe.render_effects = self.effects;
        probe.concave_frame = self.frame;
        self.tiers.clone_into(&mut probe.concave_tiers);
        self.ids.clone_into(&mut probe.concave_tier_ids);
    }

    /// Free names and identities before replacing the flat tiers. Reinsert each concave tier
    /// with its saved id so neither applying the batch nor replaying it allocates an id.
    pub(super) fn edits_to(&self, saved: &Self, schedule: Option<Edit>) -> Vec<Edit> {
        let concave_differs = !self.same_concave(saved);
        let mut edits = Vec::new();
        if concave_differs {
            edits.extend(
                (0..self.tiers.len())
                    .rev()
                    .map(|index| Edit::RemoveConcaveTier { index }),
            );
        }
        edits.extend(schedule);
        if self.preform != saved.preform {
            edits.push(Edit::SetPreform {
                preform: saved.preform.clone(),
            });
        }
        if self.y_offset.to_bits() != saved.y_offset.to_bits() {
            edits.push(Edit::SetPreformYOffset {
                y_offset: saved.y_offset,
            });
        }
        if self.width.map(f64::to_bits) != saved.width.map(f64::to_bits) {
            edits.push(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: saved.width,
            });
        }
        if self.material != saved.material {
            edits.push(Edit::SetMaterial {
                material: Box::new(saved.material.clone()),
            });
        }
        if self.range != saved.range {
            edits.push(Edit::SetRiRangeChoice {
                choice: saved.range,
            });
        }
        if self.plan != saved.plan {
            edits.push(Edit::SetCrystalAxisPlan {
                plan: saved.plan.cloned(),
            });
        }
        if self.effects != saved.effects {
            edits.push(Edit::SetRenderEffects {
                effects: saved.effects,
            });
        }
        if concave_differs {
            edits.extend(saved.tiers.iter().zip(saved.ids).enumerate().map(
                |(index, (tier, &id))| Edit::InsertConcaveTier {
                    index,
                    tier: tier.clone(),
                    id,
                },
            ));
        }
        edits
    }
}
