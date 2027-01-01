//! Scratch-field change detection.
//!
//! A refresh that re-seeds every form field from the design would silently overwrite
//! an unrelated in-progress edit. A UI keeps one [`PushedScratch`] per design and
//! calls [`PushedScratch::record`] once per refresh. The returned [`ScratchGroups`]
//! gates which fields the UI re-seeds.

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut_core::{Design, MaterialSelection, PreformSpec};

/// The last-pushed value of every design-derived group a form mirrors.
///
/// The first refresh after New or Load reports every group as changed.
#[derive(Default)]
pub struct PushedScratch {
    material: Option<MaterialSelection>,
    gear_teeth: Option<i32>,
    symmetry: Option<(u32, bool)>,
    preform: Option<PreformSpec>,
    preform_y_offset_bits: Option<u64>,
    girdle_width: GirdleWidthPush,
    meta: ScratchMeta,
    /// The printed figures' bits; `None`: nothing pushed yet.
    printed: Option<[Option<u64>; 5]>,
}

#[derive(Default)]
struct ScratchMeta {
    headers: Option<Vec<String>>,
    footnotes: Option<Vec<String>>,
    gear_index_offset_bits: Option<u64>,
}

#[derive(Default, PartialEq)]
enum GirdleWidthPush {
    #[default]
    Unobserved,
    Observed(Option<f64>),
}

/// An independently re-seeded group of form fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScratchGroup {
    /// The material selection.
    Material,
    /// The gear tooth count.
    Gear,
    /// The symmetry order and mirror flag.
    Symmetry,
    /// The preform specification.
    Preform,
    /// The preform's Y offset. A display in millimetres also needs the current solve scale.
    PreformOffset,
    /// The girdle width.
    Girdle,
    /// The headers, footnotes and gear index offset.
    Meta,
    /// The printed proportions of the source.
    Printed,
}

impl ScratchGroup {
    const fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// Independent groups that changed since the preceding push.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ScratchGroups(u8);

impl ScratchGroups {
    /// Every group, as reported by a first push.
    pub const ALL: Self = Self(
        ScratchGroup::Material.bit()
            | ScratchGroup::Gear.bit()
            | ScratchGroup::Symmetry.bit()
            | ScratchGroup::Preform.bit()
            | ScratchGroup::PreformOffset.bit()
            | ScratchGroup::Girdle.bit()
            | ScratchGroup::Meta.bit()
            | ScratchGroup::Printed.bit(),
    );

    /// Whether this group needs a re-seed.
    #[must_use]
    pub const fn changed(self, group: ScratchGroup) -> bool {
        self.0 & group.bit() != 0
    }

    /// Whether the refresh can leave every group alone.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    const fn set(&mut self, group: ScratchGroup, changed: bool) {
        if changed {
            self.0 |= group.bit();
        }
    }
}

impl PushedScratch {
    /// Compares the current design with the last push and updates the changed slots.
    ///
    /// Call once per refresh and use the same result for every group. A second call
    /// would compare against a snapshot already updated during that refresh.
    pub fn record(
        &mut self,
        design: &Design,
        printed: Option<&ExternalProportions>,
    ) -> ScratchGroups {
        use ScratchGroup::{
            Gear, Girdle, Material, Meta, Preform, PreformOffset, Printed, Symmetry,
        };

        let mut groups = ScratchGroups::default();
        groups.set(Material, record_value(&mut self.material, &design.material));
        groups.set(
            Gear,
            record_value(&mut self.gear_teeth, &design.meta.gear_teeth),
        );
        groups.set(
            Symmetry,
            record_value(
                &mut self.symmetry,
                &(design.meta.symmetry_order, design.meta.mirror),
            ),
        );
        groups.set(Preform, record_value(&mut self.preform, &design.preform));
        groups.set(
            PreformOffset,
            record_value(
                &mut self.preform_y_offset_bits,
                &design.preform_y_offset.to_bits(),
            ),
        );

        let girdle_width = GirdleWidthPush::Observed(design.girdle_diameter_mm);
        if self.girdle_width != girdle_width {
            self.girdle_width = girdle_width;
            groups.set(Girdle, true);
        }

        let headers = record_value(&mut self.meta.headers, &design.meta.headers);
        let footnotes = record_value(&mut self.meta.footnotes, &design.meta.footnotes);
        let gear_index_offset = record_value(
            &mut self.meta.gear_index_offset_bits,
            &design.meta.gear_index_offset.to_bits(),
        );
        groups.set(Meta, headers || footnotes || gear_index_offset);
        let bits = printed.map_or([None; 5], |p| {
            [p.vol_w3, p.lw, p.cw, p.pw, p.hw].map(|figure| figure.map(f64::to_bits))
        });
        groups.set(Printed, record_value(&mut self.printed, &bits));
        groups
    }
}

fn record_value<T: Clone + PartialEq>(slot: &mut Option<T>, value: &T) -> bool {
    if slot.as_ref() == Some(value) {
        return false;
    }
    *slot = Some(value.clone());
    true
}

#[cfg(test)]
mod tests;
