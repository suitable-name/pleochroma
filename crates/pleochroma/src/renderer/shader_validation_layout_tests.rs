//! Adapter-free check that the megakernel's parameter structs, as naga lays them out, match the
//! Rust structs they are uploaded from.

use core::mem::offset_of;

use super::shader_validation_tests::{
    SHADERS,
    module_cache::{ValidatedModule, validated},
};

mod kinds;

/// The WGSL type of one struct member: the scalar kind and width, and whether it is a vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WgslKind {
    /// `f32`.
    F32,
    /// `u32`.
    U32,
    /// `i32`.
    I32,
    /// `vec3<f32>`.
    Vec3F32,
    /// `vec4<f32>`.
    Vec4F32,
}

impl WgslKind {
    /// Whether the naga type `inner` is this kind.
    fn matches(self, inner: &naga::TypeInner) -> bool {
        match (self, inner) {
            (Self::F32, naga::TypeInner::Scalar(scalar)) => *scalar == naga::Scalar::F32,
            (Self::U32, naga::TypeInner::Scalar(scalar)) => *scalar == naga::Scalar::U32,
            (Self::I32, naga::TypeInner::Scalar(scalar)) => *scalar == naga::Scalar::I32,
            (Self::Vec3F32, naga::TypeInner::Vector { size, scalar }) => {
                *size == naga::VectorSize::Tri && *scalar == naga::Scalar::F32
            }
            (Self::Vec4F32, naga::TypeInner::Vector { size, scalar }) => {
                *size == naga::VectorSize::Quad && *scalar == naga::Scalar::F32
            }
            _ => false,
        }
    }
}

/// The WGSL kind a Rust field type is uploaded as.
trait HasWgslKind {
    /// The kind of this type.
    const KIND: WgslKind;
}

impl HasWgslKind for f32 {
    const KIND: WgslKind = WgslKind::F32;
}

impl HasWgslKind for u32 {
    const KIND: WgslKind = WgslKind::U32;
}

impl HasWgslKind for i32 {
    const KIND: WgslKind = WgslKind::I32;
}

impl HasWgslKind for [f32; 3] {
    const KIND: WgslKind = WgslKind::Vec3F32;
}

impl HasWgslKind for [f32; 4] {
    const KIND: WgslKind = WgslKind::Vec4F32;
}

/// The kind of the field `get` selects from `S`; the field type picks it.
fn kind_of_field<S, T: HasWgslKind>(_get: fn(&S) -> &T) -> WgslKind {
    T::KIND
}

/// One row of a field table: the field name, its Rust offset and the kind its Rust type has.
macro_rules! field {
    ($owner:ty, $name:ident) => {
        (
            stringify!($name),
            offset_of!($owner, $name),
            kind_of_field(|owner: &$owner| &owner.$name),
        )
    };
}

/// A field table row: name, offset and kind.
type FieldRow = (&'static str, usize, WgslKind);

/// The names, offsets and types naga computes for the megakernel's `GpuCameraParams` and
/// `GpuTransportParams` equal the Rust structs' field for field.
///
/// The layout echo checks (`layout_check`) use one WGSL struct for input and output, so any
/// permutation of same-sized fields echoes back unchanged, and they carry their own struct
/// copies. This test reads the structs of the shipped megakernel source, by field name.
#[test]
fn the_megakernel_param_structs_match_the_rust_layouts() {
    use crate::renderer::buffers::{GpuCameraParams, GpuTransportParams};

    let source = SHADERS[0].1;
    let (module, layouter) = parse_with_layout(source);
    let camera: [FieldRow; 8] = [
        field!(GpuCameraParams, origin),
        field!(GpuCameraParams, fov_tan),
        field!(GpuCameraParams, forward),
        field!(GpuCameraParams, width),
        field!(GpuCameraParams, right),
        field!(GpuCameraParams, height),
        field!(GpuCameraParams, up),
        field!(GpuCameraParams, num_samples),
    ];
    check_struct(
        &module.0,
        &layouter,
        "GpuCameraParams",
        size_of::<GpuCameraParams>(),
        &camera,
    )
    .unwrap_or_else(|message| panic!("{message}"));
    check_struct(
        &module.0,
        &layouter,
        "GpuTransportParams",
        size_of::<GpuTransportParams>(),
        &transport_param_fields(),
    )
    .unwrap_or_else(|message| panic!("{message}"));
}

/// Parses `source` and lays its types out.
fn parse_with_layout(source: &str) -> (ValidatedModule, naga::proc::Layouter) {
    let validated = validated("spectral_transport", source);
    let mut layouter = naga::proc::Layouter::default();
    layouter
        .update(validated.0.to_ctx())
        .expect("layouter update failed");
    (validated, layouter)
}

/// Compares the WGSL struct `name` of `module` with the Rust size and the `fields` (name, offset
/// and scalar type) of the struct it is uploaded from.
///
/// # Errors
///
/// The first difference, as text: the size, the field count, a name, an offset or a member of
/// another scalar kind or width than the Rust field.
fn check_struct(
    module: &naga::Module,
    layouter: &naga::proc::Layouter,
    name: &str,
    rust_size: usize,
    fields: &[FieldRow],
) -> Result<(), String> {
    let (members, layout) = module
        .types
        .iter()
        .find_map(|(handle, ty)| match &ty.inner {
            naga::TypeInner::Struct { members, .. } if ty.name.as_deref() == Some(name) => {
                Some((members, layouter[handle]))
            }
            _ => None,
        })
        .ok_or_else(|| format!("struct {name} not found in the megakernel source"))?;
    if layout.size as usize != rust_size {
        return Err(format!(
            "{name} size: WGSL {} against Rust {rust_size}",
            layout.size
        ));
    }
    if members.len() != fields.len() {
        return Err(format!(
            "{name}: the WGSL struct and the field table list different numbers of fields"
        ));
    }
    for (member, &(field, rust_offset, kind)) in members.iter().zip(fields) {
        if member.name.as_deref() != Some(field) {
            return Err(format!(
                "{name}: field order or name differs at offset {rust_offset}: WGSL {:?}, Rust {field}",
                member.name
            ));
        }
        if member.offset as usize != rust_offset {
            return Err(format!(
                "{name}.{field} offset: WGSL {} against Rust {rust_offset}",
                member.offset
            ));
        }
        let inner = &module.types[member.ty].inner;
        if !kind.matches(inner) {
            return Err(format!(
                "{name}.{field}: the Rust field is {kind:?}, the WGSL member is {inner:?}"
            ));
        }
    }
    Ok(())
}

/// The field names, offsets and kinds of `GpuTransportParams`, in WGSL order.
///
/// `num_tools` and the two pad words are private to `renderer::buffers::transport`, which
/// asserts their offsets (88, 120, 124) beside the struct; their kind is the `u32` they are
/// declared as there.
fn transport_param_fields() -> Vec<FieldRow> {
    use crate::renderer::buffers::GpuTransportParams as P;

    vec![
        field!(P, num_pixels),
        field!(P, max_bounces),
        field!(P, sample_offset),
        field!(P, env_mode),
        field!(P, l0),
        field!(P, studio_temp_k),
        field!(P, studio_spot_mult),
        field!(P, studio_exposure),
        field!(P, studio_light_yaw),
        field!(P, studio_light_pitch),
        field!(P, pixel_offset),
        field!(P, write_debug_buffers),
        field!(P, white_balance),
        field!(P, studio_use_d65),
        field!(P, studio_model),
        field!(P, backdrop),
        field!(P, surface_glare),
        field!(P, head_shadow_outer_cos),
        field!(P, head_shadow_inner_cos),
        field!(P, tent_flat),
        ("num_tools", 88, WgslKind::U32),
        field!(P, hdr_exposure),
        field!(P, tent_walls),
        field!(P, tent_cards),
        field!(P, tent_spark),
        field!(P, tent_ground),
        field!(P, hdr_rot_cos),
        field!(P, hdr_rot_sin),
        ("_pad_hdr_rot0", 120, WgslKind::U32),
        ("_pad_hdr_rot1", 124, WgslKind::U32),
        field!(P, sky_axis),
    ]
}
