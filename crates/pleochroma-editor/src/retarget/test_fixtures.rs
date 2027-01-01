//! Shared fixtures for the retarget tests and the retarget bench.
//!
//! Compiled for the crate's unit tests and, through the `test-fixtures` feature, for the
//! bench targets that reuse them.

use crate::{material_lookup::StoneMaterial, retarget::validity::StoneAnalysis};
use pleochroma_cut_core::{ConstraintTier, Design, MaterialSelection, PreformSpec, ScheduleMeta};

/// A `MaterialSelection` that names a catalog material.
#[must_use]
pub fn selection_named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_string()),
        ..MaterialSelection::none()
    }
}

/// A `MaterialSelection` given by its refractive index alone, with no named material.
#[must_use]
pub fn selection_at(n_d: f64) -> MaterialSelection {
    MaterialSelection {
        refractive_index_override: Some(n_d),
        ..MaterialSelection::none()
    }
}

/// The material `selection_at(n_d)` resolves to.
///
/// # Panics
///
/// Panics when the index cannot be resolved to a material.
#[must_use]
pub fn target_at(n_d: f64) -> StoneMaterial {
    crate::retarget::view::resolved_material_from_selection(&selection_at(n_d), &[], f64::NAN)
        .expect("an explicit index resolves to a material")
}

/// The standard round brilliant on its block preform, every tier pinned with a
/// `ScaleReference` mast, cut from Diamond.
#[must_use]
pub fn brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = selection_named("Diamond");
    design
}

/// [`brilliant`] as a stone of refractive index `n_d`, with its tier ids assigned.
#[must_use]
pub fn brilliant_at(n_d: f64) -> Design {
    let mut design = brilliant();
    design.material = selection_at(n_d);
    design.ensure_tier_ids();
    design
}

/// The position in `design.tiers` of the tier called `name`.
///
/// # Panics
///
/// Panics, naming `name`, when the design has no such tier.
#[must_use]
pub fn tier_named(design: &Design, name: &str) -> usize {
    design
        .tiers
        .iter()
        .position(|tier| tier.name == name)
        .unwrap_or_else(|| panic!("the design has no tier named {name}"))
}

/// Makes tier `driven` follow the relation written in `text`.
///
/// # Panics
///
/// Panics when `text` does not read as a relation.
pub fn follow(design: &mut Design, driven: usize, text: &str) {
    design.ensure_tier_ids();
    let relation = design.parse_relation(text).expect("the relation reads");
    let id = design.tier_ids[driven];
    design.tier_relations.insert(id, relation);
}

/// [`brilliant_at`] 1.72 with its Lower Girdle angle following the Pavilion Main.
///
/// The follower is 1.5 degrees steeper, which is how the standard schedule already is.
/// Returns the design, the Pavilion Main's position and the Lower Girdle's.
#[must_use]
pub fn brilliant_with_a_follower() -> (Design, usize, usize) {
    let mut design = brilliant_at(1.72);
    let main = tier_named(&design, "Pavilion Main");
    let lower = tier_named(&design, "Lower Girdle");
    follow(&mut design, lower, "[Pavilion Main] + 1.5");
    (design, main, lower)
}

/// The template's design and its solved analysis: the four designs of the retarget bench.
///
/// # Panics
///
/// Panics when `name` is not in `TEMPLATES`, when the template is not a usable spec, or when
/// its design does not solve and close.
#[must_use]
pub fn template_fixture(name: &str) -> (Design, StoneAnalysis) {
    let position = pleochroma_cut_core::templates::TEMPLATES
        .iter()
        .position(|template| template.name == name)
        .unwrap_or_else(|| panic!("template {name:?} is not in TEMPLATES"));
    let index = i32::try_from(position + 1).expect("template index fits i32");
    let design = crate::templates::gallery_design(index).expect("the template is a usable spec");
    let analysis = crate::retarget::validity::analyze(&design, false)
        .expect("the template must solve and close");
    (design, analysis)
}
