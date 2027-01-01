use pleochroma::optics::{
    chromophore::{ColorRecipe, HostData},
    materials::{CrystalSystem, GemMaterial, OpticalCharacter},
};
use pleochroma_cut_core::material::built_in_specific_gravity;
use pleochroma_editor::material_editor::form::{
    crystal_system_to_index, optical_character_to_index,
};

use super::PhysicsState;

/// What a change of the recipe proposes for the optics form.
#[derive(Debug, Clone, PartialEq)]
pub enum OpticsProposal {
    /// A new host: the whole form.
    Host(Prefill),
    /// Another mix of end members: only what depends on it.
    Mix {
        /// Mean refractive index (sodium D) of the mix.
        ri: f32,
        /// Specific gravity of the mix.
        specific_gravity: f32,
    },
}

/// The index and the gravity of the recipe's mix (`None` for the recipe: the pure host);
/// `None` for a host without end members.
pub(super) fn mix_optics(host: &HostData, recipe: Option<&ColorRecipe>) -> Option<(f32, f32)> {
    host.end_member_optics(|id| recipe.map_or(0.0, |r| r.amount(id)))
        .map(|(ri, sg)| {
            (
                pleochroma::cast::f64_to_f32(ri),
                pleochroma::cast::f64_to_f32(sg),
            )
        })
}

/// What putting `new` in the place of `old` proposes: the whole form when there was no recipe
/// of this host, else the mix when its optics moved.
pub(super) fn recipe_proposal(
    host: &HostData,
    old: Option<&ColorRecipe>,
    new: &ColorRecipe,
) -> Option<OpticsProposal> {
    let Some(old) = old.filter(|old| old.host == new.host) else {
        return Some(OpticsProposal::Host(host_prefill(host, Some(new))));
    };
    let (ri, specific_gravity) = mix_optics(host, Some(new))?;
    (mix_optics(host, Some(old)) != Some((ri, specific_gravity))).then_some(OpticsProposal::Mix {
        ri,
        specific_gravity,
    })
}

impl PhysicsState {
    /// Leaves `proposal` for [`Self::take_prefill`]. A mix that arrives while the form of a
    /// new host still waits completes that form; everything else replaces what was there.
    pub(super) const fn propose(&mut self, proposal: OpticsProposal) {
        match (&mut self.pending_prefill, proposal) {
            (
                Some(OpticsProposal::Host(waiting)),
                OpticsProposal::Mix {
                    ri,
                    specific_gravity,
                },
            ) => {
                waiting.ri = ri;
                waiting.specific_gravity = specific_gravity;
            }
            (pending, proposal) => *pending = Some(proposal),
        }
    }
}

/// The optics a host (and, for garnet-style hosts, the recipe's end-member mix) proposes.
#[derive(Debug, Clone, PartialEq)]
pub struct Prefill {
    /// Mean refractive index (sodium D).
    pub ri: f32,
    /// Fraunhofer F-C dispersion.
    pub dispersion: f32,
    /// Birefringence.
    pub birefringence: f32,
    /// Specific gravity (`0.0`: unknown).
    pub specific_gravity: f32,
    /// Crystal-system combo index.
    pub crystal_system_idx: i32,
    /// Optical-character combo index.
    pub optical_character_idx: i32,
    /// `n_beta` - `n_alpha` (biaxial).
    pub biaxial_delta: f32,
}

/// The prefill from a host's built-in material.
fn builtin_prefill(host: &HostData, b: &GemMaterial) -> Prefill {
    let sg = host
        .materials
        .iter()
        .find_map(|n| built_in_specific_gravity(n))
        .map_or_else(
            || pleochroma::cast::f64_to_f32(host.density_g_cm3),
            |s| pleochroma::cast::f64_to_f32(s.representative),
        );
    Prefill {
        ri: b.dispersion.evaluate(589.3),
        dispersion: b.dispersion.evaluate(486.1) - b.dispersion.evaluate(656.3),
        birefringence: b.birefringence_delta,
        specific_gravity: sg,
        crystal_system_idx: crystal_system_to_index(b.crystal_system),
        optical_character_idx: optical_character_to_index(b.optical_character),
        biaxial_delta: b.biaxial_delta_beta_alpha.unwrap_or(0.0),
    }
}

/// The prefill for a host with no built-in material: its optical class and density.
fn generic_prefill(host: &HostData) -> Prefill {
    let oc = match host.optical.as_str() {
        "isotropic" => OpticalCharacter::Isotropic,
        "biaxial" => OpticalCharacter::BiaxialPositive,
        _ => OpticalCharacter::UniaxialPositive,
    };
    let cs = match oc {
        OpticalCharacter::Isotropic => CrystalSystem::Cubic,
        OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative => {
            CrystalSystem::Orthorhombic
        }
        _ => CrystalSystem::Hexagonal,
    };
    let specific_gravity = pleochroma::cast::f64_to_f32(host.density_g_cm3);
    Prefill {
        ri: 1.6,
        dispersion: 0.015,
        birefringence: 0.0,
        specific_gravity,
        crystal_system_idx: crystal_system_to_index(cs),
        optical_character_idx: optical_character_to_index(oc),
        biaxial_delta: 0.0,
    }
}

/// RI/SG/crystal system prefill for `host`; end-member hosts interpolate RI and SG over the
/// recipe's fractions defined by the supplied host.
#[must_use]
pub fn host_prefill(host: &HostData, recipe: Option<&ColorRecipe>) -> Prefill {
    let builtin = host
        .materials
        .iter()
        .find_map(|name| pleochroma::render_setup::find_material(&[], name));
    let mut out = builtin.map_or_else(|| generic_prefill(host), |b| builtin_prefill(host, b));
    if let Some((ri, specific_gravity)) = mix_optics(host, recipe) {
        out.ri = ri;
        out.specific_gravity = specific_gravity;
    }
    out
}
