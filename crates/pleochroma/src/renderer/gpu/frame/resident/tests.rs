//! Tests of [`super`]: the resident kernels, their uniform blocks and the empty-frame readback.

use crate::renderer::shader_validation_tests::module_cache::validated;
use naga::TypeInner;

use super::{
    GpuReduceResidentParams, GpuTileErrorParams, RESIDENT_REDUCE_ENTRY, RESIDENT_REDUCE_SHADER_SRC,
    ResidentCheck, TILE_ERROR_ENTRY, TILE_ERROR_SHADER_SRC, resident_floats, tile_error_params,
};
use crate::{
    color::{ColorSpace, HighlightRule, gamut::KEEP_COLOR_KNEE, highlight_rule},
    renderer::adaptive::{LiveTiles, NoiseMetric, metric::L_FLOOR},
};

/// A frame with no pixels has no floats to read, so `read_resident` returns two empty
/// images and never asks the staging copy for zero elements (which is `EmptyRead`, and so a
/// lost device to the caller).
#[test]
fn an_empty_resident_frame_has_nothing_to_read() {
    assert_eq!(resident_floats(0, 7), Ok(None));
    assert_eq!(resident_floats(7, 0), Ok(None));
    assert_eq!(resident_floats(0, 0), Ok(None));
    assert_eq!(resident_floats(4, 3), Ok(Some(36)));
}

/// A frame whose pixel count does not fit u32 (a product that wraps a 32-bit `usize` and the
/// layout's own index) is refused with the typed error instead of sizing a read from a bare
/// product.
#[test]
fn a_resident_frame_whose_pixel_count_overflows_u32_is_refused() {
    use crate::renderer::scene_admission::SceneError;
    assert_eq!(
        resident_floats(1 << 16, 1 << 16),
        Err(SceneError::FrameSize)
    );
    assert_eq!(resident_floats(u32::MAX, 2), Err(SceneError::FrameSize));
}

/// The byte size naga computes for the struct `name` of `module`.
fn struct_span(module: &naga::Module, name: &str) -> Option<u32> {
    module
        .types
        .iter()
        .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
            (Some(n), TypeInner::Struct { span, .. }) if n == name => Some(*span),
            _ => None,
        })
}

fn has_entry(module: &naga::Module, name: &str) -> bool {
    module.entry_points.iter().any(|e| e.name == name)
}

#[test]
fn both_resident_kernels_validate_and_have_their_entry_points() {
    let (reduce, _) = &*validated("reduce_xyz_resident.wgsl", RESIDENT_REDUCE_SHADER_SRC);
    assert!(has_entry(reduce, RESIDENT_REDUCE_ENTRY));
    let (error, _) = &*validated("adaptive_tile_error.wgsl", TILE_ERROR_SHADER_SRC);
    assert!(has_entry(error, TILE_ERROR_ENTRY));
}

#[test]
fn the_uniform_structs_have_the_size_the_shaders_lay_out() {
    let (reduce, _) = &*validated("reduce_xyz_resident.wgsl", RESIDENT_REDUCE_SHADER_SRC);
    assert_eq!(
        struct_span(reduce, "GpuReduceResidentParams"),
        u32::try_from(size_of::<GpuReduceResidentParams>()).ok()
    );
    let (error, _) = &*validated("adaptive_tile_error.wgsl", TILE_ERROR_SHADER_SRC);
    assert_eq!(
        struct_span(error, "TileErrorParams"),
        u32::try_from(size_of::<GpuTileErrorParams>()).ok()
    );
    assert_eq!(size_of::<GpuTileErrorParams>(), 128);
}

#[test]
fn the_tile_error_uniform_carries_the_cpu_constants() {
    let live = LiveTiles::from_indices(40, 36, 16, vec![1, 5, 8]);
    let check = ResidentCheck {
        live: &live,
        samples: 48,
        odd_samples: 24,
        scale: 0.5,
        metric: NoiseMetric::AbsoluteDeltaE,
    };
    let p = tile_error_params(&check);
    assert_eq!((p.width, p.height, p.tile, p.tiles_x), (40, 36, 16, 3));
    assert_eq!((p.num_tiles, p.n_total, p.n_odd, p.metric), (3, 48, 24, 1));
    assert_eq!(
        p.keep_color,
        u32::from(highlight_rule() == HighlightRule::KeepColor)
    );
    assert_eq!(p.scale.to_bits(), 0.5_f32.to_bits());
    assert_eq!(p.l_floor.to_bits(), L_FLOOR.to_bits());
    assert_eq!(p.knee.to_bits(), KEEP_COLOR_KNEE.to_bits());
    let m = ColorSpace::Srgb.xyz_to_rgb_matrix();
    assert_eq!(p.rgb_g[..3], m[1][..]);
    let relative = tile_error_params(&ResidentCheck {
        metric: NoiseMetric::RelativeLstar,
        ..check
    });
    assert_eq!(relative.metric, 0);
}

/// The tile-error kernel binds exactly the five shipped bindings.
#[test]
fn the_tile_error_kernel_binds_only_the_five_shipped_bindings() {
    let (error, _) = &*validated("adaptive_tile_error.wgsl", TILE_ERROR_SHADER_SRC);
    let bound: Vec<(String, u32)> = error
        .global_variables
        .iter()
        .filter_map(|(_, var)| {
            let binding = var.binding.as_ref()?;
            (binding.group == 0).then(|| (var.name.clone().unwrap_or_default(), binding.binding))
        })
        .collect();
    assert_eq!(bound.len(), 5, "bindings: {bound:?}");
    // The shipped bindings keep their numbers.
    for (name, binding) in [
        ("params", 0),
        ("tile_list", 1),
        ("resident_sum", 2),
        ("resident_half_b", 3),
        ("tile_noise_out", 4),
    ] {
        assert!(
            bound.contains(&(name.to_string(), binding)),
            "{name} moved: {bound:?}"
        );
    }
}

/// The pad words of the tile-error uniform block are always zero.
#[test]
fn the_pad_words_of_the_tile_error_uniform_block_are_zero() {
    let live = LiveTiles::from_indices(40, 36, 16, vec![1, 5, 8]);
    let check = ResidentCheck {
        live: &live,
        samples: 48,
        odd_samples: 24,
        scale: 0.5,
        metric: NoiseMetric::RelativeLstar,
    };
    assert_eq!(tile_error_params(&check).pad, [0; 3]);
}
