//! Adapter-free check that the megakernel's parameter structs, as naga lays them out, match the
//! Rust structs they are uploaded from.

use naga::front::wgsl;

use super::shader_validation_tests::SHADERS;

/// The names and offsets naga computes for the megakernel's `GpuCameraParams` and
/// `GpuTransportParams` equal the Rust structs' field for field.
///
/// The layout echo checks (`layout_check`) use one WGSL struct for input and output, so any
/// permutation of same-sized fields echoes back unchanged, and they carry their own struct
/// copies. This test reads the structs of the shipped megakernel source, by field name.
#[test]
fn the_megakernel_param_structs_match_the_rust_layouts() {
    use crate::renderer::buffers::{GpuCameraParams, GpuTransportParams};
    use core::mem::offset_of;

    let source = SHADERS[0].1;
    let module = wgsl::parse_str(source).unwrap_or_else(|e| {
        panic!(
            "spectral_transport: parse failed: {}",
            e.emit_to_string(source)
        )
    });
    let mut layouter = naga::proc::Layouter::default();
    layouter
        .update(module.to_ctx())
        .expect("layouter update failed");

    check_struct(
        &module,
        &layouter,
        "GpuCameraParams",
        size_of::<GpuCameraParams>(),
        &[
            ("origin", offset_of!(GpuCameraParams, origin)),
            ("fov_tan", offset_of!(GpuCameraParams, fov_tan)),
            ("forward", offset_of!(GpuCameraParams, forward)),
            ("width", offset_of!(GpuCameraParams, width)),
            ("right", offset_of!(GpuCameraParams, right)),
            ("height", offset_of!(GpuCameraParams, height)),
            ("up", offset_of!(GpuCameraParams, up)),
            ("num_samples", offset_of!(GpuCameraParams, num_samples)),
        ],
    );
    check_struct(
        &module,
        &layouter,
        "GpuTransportParams",
        size_of::<GpuTransportParams>(),
        &transport_param_fields(),
    );
}

/// Compares the WGSL struct `name` of `module` with the Rust size and the `fields` (name and
/// offset) of the struct it is uploaded from.
fn check_struct(
    module: &naga::Module,
    layouter: &naga::proc::Layouter,
    name: &str,
    rust_size: usize,
    fields: &[(&str, usize)],
) {
    let (members, layout) = module
        .types
        .iter()
        .find_map(|(handle, ty)| match &ty.inner {
            naga::TypeInner::Struct { members, .. } if ty.name.as_deref() == Some(name) => {
                Some((members, layouter[handle]))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("struct {name} not found in the megakernel source"));
    assert_eq!(layout.size as usize, rust_size, "{name} size");
    assert_eq!(
        members.len(),
        fields.len(),
        "{name}: the WGSL struct and the field table list different numbers of fields"
    );
    for (member, &(field, rust_offset)) in members.iter().zip(fields) {
        assert_eq!(
            member.name.as_deref(),
            Some(field),
            "{name}: field order or name differs at offset {rust_offset}"
        );
        assert_eq!(member.offset as usize, rust_offset, "{name}.{field} offset");
    }
}

/// The field names and offsets of `GpuTransportParams`, in WGSL order.
///
/// `num_tools` and the two pad words are private to `renderer::buffers::transport`, which
/// asserts their offsets (88, 120, 124) beside the struct.
fn transport_param_fields() -> Vec<(&'static str, usize)> {
    use crate::renderer::buffers::GpuTransportParams;
    use core::mem::offset_of;

    vec![
        ("num_pixels", offset_of!(GpuTransportParams, num_pixels)),
        ("max_bounces", offset_of!(GpuTransportParams, max_bounces)),
        (
            "sample_offset",
            offset_of!(GpuTransportParams, sample_offset),
        ),
        ("env_mode", offset_of!(GpuTransportParams, env_mode)),
        ("l0", offset_of!(GpuTransportParams, l0)),
        (
            "studio_temp_k",
            offset_of!(GpuTransportParams, studio_temp_k),
        ),
        (
            "studio_spot_mult",
            offset_of!(GpuTransportParams, studio_spot_mult),
        ),
        (
            "studio_exposure",
            offset_of!(GpuTransportParams, studio_exposure),
        ),
        (
            "studio_light_yaw",
            offset_of!(GpuTransportParams, studio_light_yaw),
        ),
        (
            "studio_light_pitch",
            offset_of!(GpuTransportParams, studio_light_pitch),
        ),
        ("pixel_offset", offset_of!(GpuTransportParams, pixel_offset)),
        (
            "write_debug_buffers",
            offset_of!(GpuTransportParams, write_debug_buffers),
        ),
        (
            "white_balance",
            offset_of!(GpuTransportParams, white_balance),
        ),
        (
            "studio_use_d65",
            offset_of!(GpuTransportParams, studio_use_d65),
        ),
        ("studio_model", offset_of!(GpuTransportParams, studio_model)),
        ("backdrop", offset_of!(GpuTransportParams, backdrop)),
        (
            "surface_glare",
            offset_of!(GpuTransportParams, surface_glare),
        ),
        (
            "head_shadow_outer_cos",
            offset_of!(GpuTransportParams, head_shadow_outer_cos),
        ),
        (
            "head_shadow_inner_cos",
            offset_of!(GpuTransportParams, head_shadow_inner_cos),
        ),
        ("tent_flat", offset_of!(GpuTransportParams, tent_flat)),
        ("num_tools", 88),
        ("hdr_exposure", offset_of!(GpuTransportParams, hdr_exposure)),
        ("tent_walls", offset_of!(GpuTransportParams, tent_walls)),
        ("tent_cards", offset_of!(GpuTransportParams, tent_cards)),
        ("tent_spark", offset_of!(GpuTransportParams, tent_spark)),
        ("tent_ground", offset_of!(GpuTransportParams, tent_ground)),
        ("hdr_rot_cos", offset_of!(GpuTransportParams, hdr_rot_cos)),
        ("hdr_rot_sin", offset_of!(GpuTransportParams, hdr_rot_sin)),
        ("_pad_hdr_rot0", 120),
        ("_pad_hdr_rot1", 124),
    ]
}
