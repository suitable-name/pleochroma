//! The zoned variant of the shared bounce text: the anchored patches of `transport_bounce/*` and
//! the zoning units appended to it.

use super::shader_inputs::ZONING_PIECES;

/// Replaces the single occurrence of the one-line `anchor` in `text` with `replacement`.
///
/// Panics when `anchor` is absent or ambiguous, so a later edit to the default shader text
/// that moves an anchor fails the build loudly instead of silently dropping the
/// zoned absorption.
fn patch_once(text: &str, anchor: &str, replacement: &str, what: &str) -> String {
    let count = text.matches(anchor).count();
    assert!(
        count == 1,
        "zoning shader patch `{what}`: the anchor {anchor:?} occurs {count} times in the \
         transport_bounce pieces (expected exactly 1); the default shader text moved, update \
         build.rs"
    );
    text.replacen(anchor, replacement, 1)
}

/// Appends the zone table, the biaxial curves and the inclusion block to `GpuGemMaterial`.
///
/// This is anchored patch 1 of [`zoned_bounce_shared`], applied to `text`. Both the zoned
/// bounce text and the layout echo units are built through it, so they declare one material.
///
/// # Panics
///
/// When the anchor line is absent or ambiguous in `text`.
#[must_use]
pub fn with_zone_table_field(text: &str) -> String {
    patch_once(
        text,
        "extraordinary_param_b: vec4<f32>,",
        "extraordinary_param_b: vec4<f32>,\n    // Zone table, appended at byte offset 592.\n    zones: GpuZoneTable,\n    \
         // Biaxial principal-index curves, appended at byte offset 3168.\n    \
         biaxial_curves: GpuBiaxialCurves,\n    \
         // Oriented-inclusion block, appended at byte offset 3248 (the struct is 3552 bytes).\n    \
         inclusions: GpuInclusionBlock,",
        "GpuGemMaterial.zones",
    )
}

/// The zoned variant of the shared bounce text (`transport_bounce/*` concatenated): two
/// anchored patches plus the zoned units appended. Everything else is the default text.
///
/// 1. the `GpuGemMaterial` struct gains its trailing `zones: GpuZoneTable` field (the Rust
///    twin appends the table at offset 592, `renderer::buffers::GpuGemMaterial::zones`), then
///    `biaxial_curves: GpuBiaxialCurves` (offset 3168) and `inclusions: GpuInclusionBlock`
///    (offset 3248), so the struct is 3552 bytes in every shader built from the bounce text.
///    The two block structs are declared in `transport_bounce/02_scene_bindings.wgsl`;
/// 2. the homogeneous interior-absorption branch of `transport_bounce_step` becomes
///    `if (zoned) { zoned_interior_absorption(..) } else if (<the original condition>) {`.
///
/// WGSL allows module-scope declarations in any order, so the units are simply appended.
///
/// # Panics
///
/// When an anchor line is absent or ambiguous in `bounce_shared`.
#[must_use]
pub fn zoned_bounce_shared(read: &dyn Fn(&str) -> String, bounce_shared: &str) -> String {
    let with_table = with_zone_table_field(bounce_shared);
    let with_call = patch_once(
        &with_table,
        "if (!material_scatters()) {",
        "if (material.zones.header.zone_count > 0u && !material_scatters()) {\n                \
         // Zoned stone: per-zone absorption of this segment.\n                \
         zoned_interior_absorption(\n                    \
         hit.t, (*s).origin, (*s).dir, wave_dir_at_bounce, rc, (*s).is_extraordinary,\n                \
         );\n            \
         } else if (!material_scatters()) {",
        "zoned interior absorption branch",
    );
    let mut out = with_call;
    out.push_str("\n// ---- zoning units (shaders/zoning/*.wgsl) ----\n");
    for piece in ZONING_PIECES {
        let text = read(piece);
        out.push_str(&text);
        out.push('\n');
    }
    out
}
