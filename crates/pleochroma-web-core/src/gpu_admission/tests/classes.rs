//! The material classes: which are admitted, the classifier, the kernel lists and class keys.

use super::*;

fn sorted_names(names: &[&str]) -> Vec<String> {
    let mut sorted: Vec<String> = names.iter().map(|name| (*name).to_string()).collect();
    sorted.sort_unstable();
    sorted
}

/// Pins the shipped admission: only the isotropic class reaches the GPU in the browser. A class
/// joins `ADMITTED_CLASSES` only after its browser probes pass, and this test changes with it.
#[test]
fn only_the_isotropic_class_is_admitted_until_the_probes_pass() {
    assert_eq!(ADMITTED_CLASSES, &[ISOTROPIC_CLASS]);
    assert!(is_class_admitted(ISOTROPIC_CLASS));
    assert!(!is_class_admitted(UNIAXIAL_CLASS));
    assert!(!is_class_admitted(BIAXIAL_CLASS));
}

/// The class is the kind bits of the renderer's own `classify_material`.
#[test]
fn material_class_equals_the_renderers_own_classifier_for_every_built_in() {
    use pleochroma::renderer::gpu::frame::{classify_material, material_class as renderer_class};

    for material in GemMaterial::built_in() {
        assert_eq!(
            classify_material(material) & renderer_class::KIND_MASK,
            material_class(material),
            "{}",
            material.name
        );
    }
}

/// The GPU upload (`GpuGemMaterial::encode`) makes the same derivation as the classifier, so
/// every built-in material must agree with its flags.
#[test]
fn material_class_agrees_with_the_gpu_upload_for_every_built_in() {
    use pleochroma::renderer::buffers::GpuGemMaterial;

    let (mut isotropic, mut uniaxial, mut biaxial) = (0, 0, 0);
    for material in GemMaterial::built_in() {
        let encoded = GpuGemMaterial::encode(material);
        let expected = if encoded.dispersion.is_anisotropic == 0 {
            ISOTROPIC_CLASS
        } else if encoded.dispersion.has_biaxial_delta != 0 {
            BIAXIAL_CLASS
        } else {
            UNIAXIAL_CLASS
        };
        assert_eq!(material_class(material), expected, "{}", material.name);
        match expected {
            ISOTROPIC_CLASS => isotropic += 1,
            UNIAXIAL_CLASS => uniaxial += 1,
            _ => biaxial += 1,
        }
    }
    assert!(
        isotropic > 0 && uniaxial > 0 && biaxial > 0,
        "the built-ins cover all three classes ({isotropic}/{uniaxial}/{biaxial})"
    );
}

#[test]
fn scene_material_class_names_the_class_of_catalogue_stones() {
    assert_eq!(
        scene_material_class(&spec_with("Diamond")),
        Some(ISOTROPIC_CLASS)
    );
    assert_eq!(
        scene_material_class(&spec_with("Zircon")),
        Some(UNIAXIAL_CLASS)
    );
    let topaz = GemMaterial::built_in()
        .iter()
        .find(|material| material.biaxial_delta_beta_alpha.is_some())
        .expect("the built-ins have a biaxial stone");
    assert_eq!(
        scene_material_class(&spec_with(&topaz.name)),
        Some(BIAXIAL_CLASS)
    );
    assert_eq!(scene_material_class(&spec_with("No Such Stone")), None);
}

/// The kernel names the desktop wavefront builds for `class` and the three scene conditions,
/// sorted.
fn desktop_kernel_names(
    class: u32,
    frosted: bool,
    scatters: bool,
    hdr_scatter: bool,
) -> Vec<String> {
    use pleochroma::renderer::gpu::event_wavefront::kernels::kernels_for;

    let mut names: Vec<String> = kernels_for(class, frosted, scatters, hdr_scatter)
        .iter()
        .map(|kernel| format!("{kernel:?}"))
        .collect();
    names.sort_unstable();
    names
}

/// The names this crate would compile for a stone of `kind` that needs `features`, sorted:
/// the base set plus the kernels of each feature.
fn web_kernel_names(kind: u32, features: FeatureSet) -> Vec<String> {
    let mut names: Vec<&str> = kernels_for_class(kind).to_vec();
    for feature in features.iter() {
        names.extend_from_slice(feature.kernels());
    }
    sorted_names(&names)
}

/// The base set plus the kernels of the needed features name exactly the kernels the desktop
/// wavefront builds for that stone with the browser's pipeline variant, for every kind and
/// every combination of frosted facets, scattering and scattering under an HDR map. This is
/// what keeps the name tables from drifting away from `kernels_for`.
#[test]
fn base_set_plus_features_match_the_event_wavefront_kernel_selection() {
    for kind in [ISOTROPIC_CLASS, UNIAXIAL_CLASS, BIAXIAL_CLASS] {
        let variant = browser_pipeline_class(kind);
        for (frosted, scatters, hdr_scatter) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (false, true, true),
            (true, true, false),
            (true, true, true),
        ] {
            let mut features = FeatureSet::EMPTY;
            if scatters {
                features = features.with(KernelFeature::Scattering);
            }
            if hdr_scatter {
                features = features.with(KernelFeature::ScatterNee);
            }
            if frosted {
                features = features.with(KernelFeature::Frosted);
            }
            assert_eq!(
                web_kernel_names(kind, features),
                desktop_kernel_names(variant, frosted, scatters, hdr_scatter),
                "class {kind}, frosted {frosted}, scatters {scatters}, hdr {hdr_scatter}"
            );
        }
    }
}

/// The browser variant keeps the scattering NEE on, so the feature kernels are never empty (an
/// empty feature would be compiled for nothing).
#[test]
fn every_feature_adds_kernels_the_base_set_lacks() {
    for kind in [ISOTROPIC_CLASS, UNIAXIAL_CLASS, BIAXIAL_CLASS] {
        let variant = browser_pipeline_class(kind);
        let base = desktop_kernel_names(variant, false, false, false);
        assert_eq!(sorted_names(kernels_for_class(kind)), base, "class {kind}");
        for (feature, with) in [
            (
                KernelFeature::Scattering,
                desktop_kernel_names(variant, false, true, false),
            ),
            (
                KernelFeature::ScatterNee,
                desktop_kernel_names(variant, false, true, true),
            ),
            (
                KernelFeature::Frosted,
                desktop_kernel_names(variant, true, false, false),
            ),
        ] {
            assert!(!feature.kernels().is_empty(), "{feature:?}");
            for kernel in feature.kernels() {
                assert!(
                    !base.iter().any(|name| name.as_str() == *kernel),
                    "{kernel}"
                );
                assert!(with.iter().any(|name| name.as_str() == *kernel), "{kernel}");
            }
        }
    }
}

#[test]
fn base_lists_are_the_isotropic_set_plus_the_uniaxial_arms() {
    assert_eq!(kernels_for_class(ISOTROPIC_CLASS), ISOTROPIC_BASE_KERNELS);
    assert_eq!(kernels_for_class(BIAXIAL_CLASS), ISOTROPIC_BASE_KERNELS);
    assert_eq!(kernels_for_class(UNIAXIAL_CLASS), UNIAXIAL_BASE_KERNELS);
    assert_eq!(
        &UNIAXIAL_BASE_KERNELS[..ISOTROPIC_BASE_KERNELS.len()],
        ISOTROPIC_BASE_KERNELS
    );
    assert_eq!(
        &UNIAXIAL_BASE_KERNELS[ISOTROPIC_BASE_KERNELS.len()..],
        &[
            "ArmUniEntry",
            "ArmUniEntryTransmit",
            "ArmUniEntryFinish",
            "ArmUniInternal",
            "ArmUniInternalTransmit",
        ]
    );
    let mut names = UNIAXIAL_BASE_KERNELS.to_vec();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), UNIAXIAL_BASE_KERNELS.len());
    // An unknown class compiles the isotropic list.
    assert_eq!(kernels_for_class(0), ISOTROPIC_BASE_KERNELS);
    // The scattering, HDR scattering and frosted kernels are not in a class's base list.
    for kind in [ISOTROPIC_CLASS, UNIAXIAL_CLASS, BIAXIAL_CLASS] {
        for name in ["Scatter", "NeeHg", "ArmFrosted"] {
            assert!(!kernels_for_class(kind).contains(&name), "{name}");
        }
    }
}

/// Every class has a record of its own, and none collides with the plain adapter key or the
/// Ray-Traced key.
#[test]
fn class_keys_are_separate_and_leave_the_all_features_key_behind() {
    let isotropic = class_adapter_key(&facts(), "141", 7_u64, ISOTROPIC_CLASS);
    assert_ne!(isotropic, adapter_key(&facts(), "141", 7_u64));
    let uniaxial = class_adapter_key(&facts(), "141", 7_u64, UNIAXIAL_CLASS);
    let biaxial = class_adapter_key(&facts(), "141", 7_u64, BIAXIAL_CLASS);
    let ray = whitted_adapter_key(&facts(), "141", "7");
    let keys = [&isotropic, &uniaxial, &biaxial, &ray];
    for (i, a) in keys.iter().enumerate() {
        assert!(a.starts_with("pleochroma.admission."), "{a}");
        for b in &keys[i + 1..] {
            assert_ne!(a, b);
        }
    }
    assert_eq!(
        uniaxial,
        class_adapter_key(&facts(), "141", 7_u64, UNIAXIAL_CLASS)
    );
}

/// The constants this crate repeats are the renderer's own.
#[test]
fn browser_class_bits_are_the_renderers_feature_bits() {
    use pleochroma::renderer::gpu::frame::material_class as renderer_class;

    let variant = browser_pipeline_class(UNIAXIAL_CLASS);
    assert_eq!(
        variant,
        renderer_class::UNIAXIAL | renderer_class::NO_ORIENTED | renderer_class::NO_ZONED_ORIENTED
    );
    assert_eq!(
        browser_pipeline_class(ISOTROPIC_CLASS),
        renderer_class::ISOTROPIC
            | renderer_class::NO_ORIENTED
            | renderer_class::NO_ZONED_ORIENTED
            | renderer_class::NO_EXTRAORDINARY_DISPERSION
    );
    assert_eq!(
        browser_pipeline_class(BIAXIAL_CLASS),
        renderer_class::BIAXIAL
            | renderer_class::NO_ORIENTED
            | renderer_class::NO_ZONED_ORIENTED
            | renderer_class::NO_EXTRAORDINARY_DISPERSION
    );
    assert_eq!(class_kind(variant), UNIAXIAL_CLASS);
}

/// What the browser compiles per kind: oriented inclusions and zoning are always out, the
/// scattering NEE is always in, and only uniaxial keeps the extraordinary curve.
#[test]
fn the_browser_variant_compiles_out_only_what_a_browser_scene_cannot_reach() {
    use pleochroma::renderer::gpu::frame::material_class::pipeline_constants;

    for (class, extraordinary) in [
        (ISOTROPIC_CLASS, 0.0),
        (UNIAXIAL_CLASS, 1.0),
        (BIAXIAL_CLASS, 0.0),
    ] {
        let constants = pipeline_constants(browser_pipeline_class(class));
        assert_eq!(constants[0], ("MATERIAL_CLASS", f64::from(class)));
        assert_eq!(constants[1], ("ORIENTED_INCLUSIONS", 0.0), "class {class}");
        assert_eq!(constants[2], ("ZONED_ORIENTED", 0.0), "class {class}");
        assert_eq!(constants[3], ("SCATTER_NEE", 1.0), "class {class}");
        assert_eq!(
            constants[4],
            ("EXTRAORDINARY_DISPERSION", extraordinary),
            "class {class}"
        );
    }
}

#[test]
fn values_that_are_no_material_class_pass_through_the_browser_variant() {
    assert_eq!(browser_pipeline_class(0), 0);
    assert_eq!(browser_pipeline_class(WHITTED_CLASS), WHITTED_CLASS);
    assert_eq!(class_kind(WHITTED_CLASS), WHITTED_CLASS);
    assert_eq!(class_kind(0), 0);
    assert_eq!(browser_pass_class(0), None);
    // A value that already carries feature bits maps to the same variant as its kind.
    for kind in [ISOTROPIC_CLASS, UNIAXIAL_CLASS, BIAXIAL_CLASS] {
        assert_eq!(
            browser_pipeline_class(browser_pipeline_class(kind)),
            browser_pipeline_class(kind)
        );
        assert_eq!(class_kind(browser_pipeline_class(kind)), kind);
    }
}

/// The pass class of every built-in stone is the variant that was compiled for its kind, never
/// another one; a stone is refused only when it has oriented inclusions or an extraordinary
/// curve outside the uniaxial class, which the variant compiled out.
#[test]
fn every_built_in_stone_traces_with_the_variant_that_was_compiled_for_its_kind() {
    use pleochroma::renderer::{buffers::GpuGemMaterial, gpu::frame::classify_material};

    let mut accepted = 0;
    for material in GemMaterial::built_in() {
        let kind = material_class(material);
        let encoded = GpuGemMaterial::encode(material);
        let reachable = material.oriented_inclusions().is_none()
            && (kind == UNIAXIAL_CLASS || encoded.has_extraordinary_dispersion == 0);
        let expected = reachable.then(|| browser_pipeline_class(kind));
        assert_eq!(
            browser_pass_class(classify_material(material)),
            expected,
            "{}",
            material.name
        );
        accepted += usize::from(reachable);
    }
    assert!(accepted > 0, "some built-in stone is reachable");
    for name in ["Diamond", "Zircon", "Quartz"] {
        let material = GemMaterial::by_name(name).expect("built-in material");
        assert!(
            browser_pass_class(classify_material(&material)).is_some(),
            "{name}"
        );
    }
}

/// A stone that needs a feature the browser variant compiled out is refused, not traced with
/// a pipeline that would silently drop the feature.
#[test]
fn a_stone_needing_a_compiled_out_feature_gets_no_pass_class() {
    use pleochroma::renderer::gpu::frame::material_class as c;

    // Oriented inclusions, zoned oriented inclusions, an extraordinary curve on an isotropic or
    // biaxial kind: each needs a feature the variant removed.
    assert_eq!(
        browser_pass_class(c::ISOTROPIC | c::NO_ZONED_ORIENTED),
        None
    );
    assert_eq!(browser_pass_class(c::ISOTROPIC | c::NO_SCATTER_NEE), None);
    assert_eq!(browser_pass_class(c::ISOTROPIC), None);
    assert_eq!(
        browser_pass_class(c::BIAXIAL | c::NO_ORIENTED | c::NO_ZONED_ORIENTED),
        None
    );
    // The same stones without those needs are accepted, and a uniaxial curve is kept.
    assert_eq!(
        browser_pass_class(c::UNIAXIAL | c::NO_ORIENTED | c::NO_ZONED_ORIENTED),
        Some(browser_pipeline_class(UNIAXIAL_CLASS))
    );
    assert_eq!(
        browser_pass_class(
            c::UNIAXIAL | c::NO_ORIENTED | c::NO_ZONED_ORIENTED | c::NO_EXTRAORDINARY_DISPERSION
        ),
        Some(browser_pipeline_class(UNIAXIAL_CLASS))
    );
    assert_eq!(
        browser_pass_class(
            c::BIAXIAL | c::NO_ORIENTED | c::NO_ZONED_ORIENTED | c::NO_EXTRAORDINARY_DISPERSION
        ),
        Some(browser_pipeline_class(BIAXIAL_CLASS))
    );
}

/// The kernel lists and the compiled mark follow the kind, so a feature-carrying value finds
/// the same list as its kind.
#[test]
fn kernel_lists_follow_the_kind_of_a_class_value() {
    assert_eq!(
        kernels_for_class(browser_pipeline_class(UNIAXIAL_CLASS)),
        UNIAXIAL_BASE_KERNELS
    );
    assert_eq!(
        kernels_for_class(browser_pipeline_class(ISOTROPIC_CLASS)),
        ISOTROPIC_BASE_KERNELS
    );
    assert_eq!(
        kernels_for_class(browser_pipeline_class(BIAXIAL_CLASS)),
        ISOTROPIC_BASE_KERNELS
    );
}

/// A changed compiled variant is a new record: the key carries the variant number.
#[test]
fn the_class_key_carries_the_compiled_variant() {
    let key = class_adapter_key(&facts(), "141", 7_u64, ISOTROPIC_CLASS);
    assert_eq!(
        key,
        adapter_key(&facts(), "141", format!("7:c1:p{BROWSER_PIPELINE_VARIANT}"))
    );
    assert_ne!(
        key,
        adapter_key(
            &facts(),
            "141",
            format!("7:c1:p{}", BROWSER_PIPELINE_VARIANT + 1)
        )
    );
}

#[test]
fn class_labels_name_the_three_classes() {
    assert_eq!(class_label(ISOTROPIC_CLASS), "isotropic");
    assert_eq!(class_label(UNIAXIAL_CLASS), "uniaxial");
    assert_eq!(class_label(BIAXIAL_CLASS), "biaxial");
}
