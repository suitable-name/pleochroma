//! The stored spelling of a library row's crystal system and optical character, and the
//! optic-sign rule that infers a biaxial character from a stored delta. Re-exported by
//! [`super`] under their original paths.

use pleochroma::optics::materials::{CrystalSystem, OpticalCharacter};

/// Every crystal system, for reading a stored name back.
pub(super) const CRYSTAL_SYSTEMS: [CrystalSystem; 7] = [
    CrystalSystem::Cubic,
    CrystalSystem::Tetragonal,
    CrystalSystem::Hexagonal,
    CrystalSystem::Trigonal,
    CrystalSystem::Orthorhombic,
    CrystalSystem::Monoclinic,
    CrystalSystem::Triclinic,
];

/// Every optical character, for reading a stored name back.
pub(super) const OPTICAL_CHARACTERS: [OpticalCharacter; 5] = [
    OpticalCharacter::Isotropic,
    OpticalCharacter::UniaxialPositive,
    OpticalCharacter::UniaxialNegative,
    OpticalCharacter::BiaxialPositive,
    OpticalCharacter::BiaxialNegative,
];

/// A crystal system's `Debug` name, e.g. `"Trigonal"`: what a library row stores.
#[must_use]
pub const fn crystal_system_name(system: CrystalSystem) -> &'static str {
    match system {
        CrystalSystem::Cubic => "Cubic",
        CrystalSystem::Tetragonal => "Tetragonal",
        CrystalSystem::Hexagonal => "Hexagonal",
        CrystalSystem::Trigonal => "Trigonal",
        CrystalSystem::Orthorhombic => "Orthorhombic",
        CrystalSystem::Monoclinic => "Monoclinic",
        CrystalSystem::Triclinic => "Triclinic",
    }
}

/// Inverse of [`crystal_system_name`]. `None` for anything unrecognized.
///
/// A hand-edited database, or a name from a newer build, gives such a name. The caller then
/// treats it like an absent field and keeps what `GemMaterial::new_custom` infers.
#[must_use]
pub fn crystal_system_from_name(name: &str) -> Option<CrystalSystem> {
    CRYSTAL_SYSTEMS
        .iter()
        .copied()
        .find(|system| crystal_system_name(*system) == name)
}

/// An optical character's `Debug` name, e.g. `"UniaxialNegative"`: what a library row stores.
#[must_use]
pub const fn optical_character_name(character: OpticalCharacter) -> &'static str {
    match character {
        OpticalCharacter::Isotropic => "Isotropic",
        OpticalCharacter::UniaxialPositive => "UniaxialPositive",
        OpticalCharacter::UniaxialNegative => "UniaxialNegative",
        OpticalCharacter::BiaxialPositive => "BiaxialPositive",
        OpticalCharacter::BiaxialNegative => "BiaxialNegative",
    }
}

/// Inverse of [`optical_character_name`], with the same "unrecognised is `None`" contract as
/// [`crystal_system_from_name`].
#[must_use]
pub fn optical_character_from_name(name: &str) -> Option<OpticalCharacter> {
    OPTICAL_CHARACTERS
        .iter()
        .copied()
        .find(|character| optical_character_name(*character) == name)
}

/// Whether `character` is one of the two biaxial optical characters (the only ones a
/// `biaxial_delta_beta_alpha` means anything for).
#[must_use]
pub const fn is_biaxial(character: OpticalCharacter) -> bool {
    matches!(
        character,
        OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative
    )
}

/// The biaxial optical character implied by a stored `n_beta - n_alpha`, by the optic-sign rule.
///
/// A biaxial crystal has three principal indices `alpha < beta < gamma`. It is optically
/// POSITIVE when `beta` lies nearer `alpha` (`gamma` is then the acute bisectrix) and NEGATIVE
/// when `beta` lies nearer `gamma`. With `delta_beta_alpha = beta - alpha` and
/// `birefringence = gamma - alpha` (the full spread, as `GemMaterial::birefringence_delta`
/// holds it for a biaxial material) that reads
///
/// ```text
/// positive:  beta - alpha < gamma - beta   <=>   2 * delta_beta_alpha < birefringence
/// negative:  otherwise
/// ```
///
/// The boundary `2 * delta_beta_alpha == birefringence` (`beta` exactly halfway) is NEGATIVE:
/// positive needs `beta` strictly nearer `alpha`. The sign of `birefringence` is ignored (the
/// uniaxial inference of `GemMaterial::new_custom` reads it signed, a biaxial spread is a
/// magnitude), so its absolute value stands for `gamma - alpha`.
///
/// `None` when the pair cannot describe a biaxial material: a delta that is not finite, zero or
/// negative, a birefringence that is not finite, or a delta larger than the birefringence
/// (`beta` would lie beyond `gamma`). A delta equal to the birefringence (`beta` on `gamma`) is
/// still NEGATIVE, by the rule above. The caller then keeps the character it already has.
///
/// Callers use this when a stored delta comes with no readable optical-character name (older
/// rows, hand-edited files, the web protocol's custom-material spec). The delta is only ever
/// written for a biaxial material, so its presence is evidence of one. A name that parses
/// always wins.
#[must_use]
pub const fn biaxial_character_from_deltas(
    delta_beta_alpha: f64,
    birefringence: f64,
) -> Option<OpticalCharacter> {
    let gamma_minus_alpha = birefringence.abs();
    let usable = delta_beta_alpha.is_finite()
        && gamma_minus_alpha.is_finite()
        && delta_beta_alpha > 0.0
        && delta_beta_alpha <= gamma_minus_alpha;
    if !usable {
        return None;
    }
    Some(if 2.0 * delta_beta_alpha < gamma_minus_alpha {
        OpticalCharacter::BiaxialPositive
    } else {
        OpticalCharacter::BiaxialNegative
    })
}
