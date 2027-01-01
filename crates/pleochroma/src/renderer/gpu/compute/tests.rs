use super::{class_kind_name, constants_class_name, shard_cache_wanted};

/// A shard gets a cache object only with the device feature and a cache folder.
#[test]
fn a_shard_cache_needs_the_feature_and_a_folder() {
    assert!(shard_cache_wanted(true, true));
    assert!(!shard_cache_wanted(true, false));
    assert!(!shard_cache_wanted(false, true));
    assert!(!shard_cache_wanted(false, false));
}

/// Without a cache folder `create_pipeline_cache_shard` creates no cache object and loads no
/// blob, whatever the device offers.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn without_a_folder_no_cache_object_is_created() {
    if crate::renderer::gpu::pipeline_cache::configured() {
        // Another test of this binary set a folder: the skip cannot be observed.
        return;
    }
    let Some(ctx) = crate::renderer::gpu::test_support::require_gpu() else {
        return;
    };
    let opened = super::create_pipeline_cache_shard(
        crate::renderer::gpu::pipeline_cache::folder(),
        &ctx.device,
        &ctx.adapter.get_info(),
        "shard",
    );
    assert!(opened.is_none());
}

/// The pass class words follow the kind bits of the pipeline constants.
#[test]
fn the_class_word_follows_the_material_class_constant() {
    assert_eq!(class_kind_name(1), "isotropic");
    assert_eq!(class_kind_name(2), "uniaxial");
    assert_eq!(class_kind_name(3), "biaxial");
    assert_eq!(class_kind_name(0), "");
    assert_eq!(constants_class_name(&[("MATERIAL_CLASS", 2.0)]), "uniaxial");
    assert_eq!(constants_class_name(&[("SCATTER_NEE", 1.0)]), "");
    assert_eq!(constants_class_name(&[]), "");
}

/// The class word of a constant rounds like `value.round().clamp(0, 3)` did, with no
/// lint exception: halves round up, out-of-range values clamp.
#[test]
fn the_class_word_rounds_and_clamps_the_constant() {
    let word = |v: f64| constants_class_name(&[("MATERIAL_CLASS", v)]);
    assert_eq!(word(0.49), "");
    assert_eq!(word(0.5), "isotropic");
    assert_eq!(word(1.49), "isotropic");
    assert_eq!(word(1.5), "uniaxial");
    assert_eq!(word(2.5), "biaxial");
    assert_eq!(word(99.0), "biaxial");
    assert_eq!(word(-4.0), "");
    assert_eq!(word(f64::NAN), "");
}
