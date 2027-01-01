//! The hash of the material overrides a design file states, for the cached-render fingerprints.
//!
//! A design file can recolor its stone (a body color, its N-band form, a stone color pattern or a
//! color variant), bring its own refractive index, or carry the snapshot of a custom material.
//! The picture of such a design differs from the one of the same material without them, but the
//! staleness scans never open a design file: the library keeps this hash in
//! `diagram_entries.material_override_hash`, written when the design is imported or saved
//! (`crate::local::apply_imported_extras`), and the preview writer and the scan both read it
//! from there.
//!
//! The hash is persisted, so it must not depend on the standard library's hasher: it is 64-bit
//! FNV-1a of the `Debug` text of the stated fields. The name and the specific gravity of the
//! table are not part of it (the name is the material state's own, and a weight draws nothing).

use super::native_design::parse_document;
use pleochroma_formats::native::design::DesignFile;

/// The 64-bit FNV-1a offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// The 64-bit FNV-1a prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// The hash of the overrides `file`'s `[material]` table states; `0` when it states none, and
/// never `0` otherwise.
#[must_use]
pub fn material_override_hash_of(file: &DesignFile) -> u64 {
    let table = &file.material;
    if table.body_color_override.is_none()
        && table.body_color_bands_override.is_none()
        && table.absorption_path_scale_override.is_none()
        && table.color_pattern_override.is_none()
        && table.color_variant.is_none()
        && table.refractive_index_override.is_none()
        && table.custom.is_none()
    {
        return 0;
    }
    let text = format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
        table.body_color_override,
        table.body_color_bands_override,
        table.absorption_path_scale_override,
        table.color_pattern_override,
        table.color_variant,
        table.refractive_index_override,
        table.custom,
    );
    text.bytes()
        .fold(FNV_OFFSET, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
        })
        .max(1)
}

/// [`material_override_hash_of`] for a stored design file (`.psdd` bytes); `None` for bytes that
/// are not a readable design file. The file's attachments are not decoded.
#[must_use]
pub fn material_override_hash_of_bytes(bytes: &[u8]) -> Option<u64> {
    Some(material_override_hash_of(&parse_document(bytes)?))
}

#[cfg(test)]
pub mod tests;
