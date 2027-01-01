//! The kernel features a stone needs: scene needs, compile units, their keys, ledger and texts.

use super::*;

/// A diamond that scatters light inside (a hazy custom stone), named `name`.
fn scattering_spec(name: &str) -> SceneSpec {
    let mut hazy = GemMaterial::diamond();
    hazy.name = name.to_string();
    hazy.scattering_sigma_s = 1.0;
    assert!(hazy.scatters(), "a positive sigma scatters");
    let mut spec = spec_with(name);
    spec.material.custom_materials = vec![hazy];
    spec
}

#[test]
fn scene_needs_follow_scattering_hdr_and_frosted_facets() {
    let plain = scene_needs(&spec_with("Diamond")).expect("a catalog stone resolves");
    assert_eq!(plain.class, ISOTROPIC_CLASS);
    assert!(plain.features.is_empty());

    let hazy = scene_needs(&scattering_spec("Hazy Diamond")).expect("a custom stone resolves");
    assert_eq!(hazy.class, ISOTROPIC_CLASS);
    assert_eq!(
        hazy.features.iter().collect::<Vec<_>>(),
        vec![KernelFeature::Scattering]
    );

    // Under an HDR map a scattering stone also needs the next-event kernel.
    let mut under_hdr = scattering_spec("Hazy Diamond");
    under_hdr.hdr_id = Some(3);
    let under_hdr = scene_needs(&under_hdr).expect("resolves");
    assert_eq!(
        under_hdr.features.iter().collect::<Vec<_>>(),
        vec![KernelFeature::Scattering, KernelFeature::ScatterNee]
    );
    // An HDR map alone needs nothing: the next-event kernel belongs to scattering.
    let mut clear_hdr = spec_with("Diamond");
    clear_hdr.hdr_id = Some(3);
    assert!(
        scene_needs(&clear_hdr)
            .expect("resolves")
            .features
            .is_empty()
    );

    let mut frosted = spec_with("Zircon");
    frosted.finishes = FinishSpec::PerFacet(vec![false, true]);
    let frosted = scene_needs(&frosted).expect("resolves");
    assert_eq!(frosted.class, UNIAXIAL_CLASS);
    assert!(frosted.features.contains(KernelFeature::Frosted));
    let mut polished = spec_with("Diamond");
    polished.finishes = FinishSpec::PerFacet(vec![false, false]);
    assert!(
        scene_needs(&polished)
            .expect("resolves")
            .features
            .is_empty()
    );

    assert_eq!(scene_needs(&spec_with("No Such Stone")), None);
}

/// A stone waits for the features it needs, per class; a feature of another class or of
/// another stone does not satisfy it.
#[test]
fn a_stone_that_needs_a_feature_waits_until_that_feature_is_compiled() {
    use pleochroma::renderer::engine::{EngineSpec, RenderEngine};

    let path = EngineSpec::default();
    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ..path
    };
    let bit = |class: u32, feature: KernelFeature| {
        class_bit(feature_unit(class, feature).expect("a material class has feature units"))
    };

    let hazy = scattering_spec("Hazy Diamond");
    assert_eq!(
        class_untested_reason(path, &hazy, 0),
        Some(REASON_SCATTER_NOT_COMPILED)
    );
    assert_eq!(
        class_untested_reason(path, &hazy, bit(ISOTROPIC_CLASS, KernelFeature::Scattering)),
        None
    );
    assert_eq!(
        class_untested_reason(path, &hazy, bit(UNIAXIAL_CLASS, KernelFeature::Scattering)),
        Some(REASON_SCATTER_NOT_COMPILED),
        "a uniaxial Scatter pipeline is another pipeline"
    );
    assert_eq!(
        class_untested_reason(path, &hazy, bit(ISOTROPIC_CLASS, KernelFeature::Frosted)),
        Some(REASON_SCATTER_NOT_COMPILED)
    );
    assert_eq!(class_untested_reason(ray, &hazy, 0), None);

    let mut under_hdr = scattering_spec("Hazy Diamond");
    under_hdr.hdr_id = Some(3);
    let scatter = bit(ISOTROPIC_CLASS, KernelFeature::Scattering);
    assert_eq!(
        class_untested_reason(path, &under_hdr, scatter),
        Some(REASON_SCATTER_NEE_NOT_COMPILED)
    );
    assert_eq!(
        class_untested_reason(
            path,
            &under_hdr,
            scatter | bit(ISOTROPIC_CLASS, KernelFeature::ScatterNee)
        ),
        None
    );

    let mut frosted = spec_with("Diamond");
    frosted.finishes = FinishSpec::PerFacet(vec![true]);
    assert_eq!(
        class_untested_reason(path, &frosted, scatter),
        Some(REASON_FROSTED_NOT_COMPILED)
    );
    assert_eq!(
        class_untested_reason(path, &frosted, bit(ISOTROPIC_CLASS, KernelFeature::Frosted)),
        None
    );

    // A plain stone never waits for a feature, and the class base set still comes first.
    assert_eq!(class_untested_reason(path, &spec_with("Diamond"), 0), None);
    let mut uniaxial_frosted = spec_with("Zircon");
    uniaxial_frosted.finishes = FinishSpec::PerFacet(vec![true]);
    assert_eq!(
        class_untested_reason(
            path,
            &uniaxial_frosted,
            bit(UNIAXIAL_CLASS, KernelFeature::Frosted)
        ),
        Some(REASON_CLASS_NOT_TESTED)
    );
    assert_eq!(
        class_untested_reason(
            path,
            &uniaxial_frosted,
            class_bit(UNIAXIAL_CLASS) | bit(UNIAXIAL_CLASS, KernelFeature::Frosted)
        ),
        None
    );
}

/// Every compile unit has an id of its own and its own bit in the pool's mask.
#[test]
fn compile_units_have_distinct_ids_and_bits_that_round_trip() {
    let mut units = vec![
        ISOTROPIC_CLASS,
        UNIAXIAL_CLASS,
        BIAXIAL_CLASS,
        WHITTED_CLASS,
    ];
    for class in [ISOTROPIC_CLASS, UNIAXIAL_CLASS, BIAXIAL_CLASS] {
        for feature in KernelFeature::ALL {
            let unit = feature_unit(class, feature).expect("a material class has feature units");
            assert_eq!(unit_class(unit), class, "{feature:?}");
            assert_eq!(unit_feature(unit), Some(feature), "class {class}");
            assert_eq!(
                kernels_for_unit(unit),
                feature.kernels(),
                "{feature:?} compiles its own kernels"
            );
            units.push(unit);
        }
        assert_eq!(unit_feature(class), None);
        assert_eq!(unit_class(class), class);
        assert_eq!(kernels_for_unit(class), kernels_for_class(class));
        // A class value that carries feature bits names the same unit as its kind.
        assert_eq!(
            feature_unit(browser_pipeline_class(class), KernelFeature::Scattering),
            feature_unit(class, KernelFeature::Scattering)
        );
    }
    let mut bits: Vec<u32> = units.iter().map(|unit| class_bit(*unit)).collect();
    assert!(
        bits.iter().all(|bit| bit.is_power_of_two()),
        "every unit fits the mask"
    );
    bits.sort_unstable();
    bits.dedup();
    assert_eq!(bits.len(), units.len(), "no two units share a bit");
    // Ray-Traced has no features, and ids that name nothing have none either.
    assert_eq!(feature_unit(WHITTED_CLASS, KernelFeature::Scattering), None);
    assert_eq!(feature_unit(0, KernelFeature::Frosted), None);
    assert_eq!(unit_feature(8), None);
    assert_eq!(unit_feature(99), None);
}

#[test]
fn feature_reasons_name_their_feature_and_nothing_else() {
    for feature in KernelFeature::ALL {
        assert_eq!(feature_for_reason(feature.reason()), Some(feature));
    }
    for other in [
        REASON_CLASS_NOT_TESTED,
        REASON_ANISOTROPIC,
        REASON_ZONED,
        REASON_UNRESOLVED,
        "",
    ] {
        assert_eq!(feature_for_reason(other), None, "{other}");
    }
    let reasons: std::collections::BTreeSet<&str> =
        KernelFeature::ALL.iter().map(|f| f.reason()).collect();
    assert_eq!(reasons.len(), KernelFeature::ALL.len());
    // Sentence fragments in the style of the existing reasons: lower case, no final period.
    for reason in reasons {
        assert!(reason.starts_with("this stone"), "{reason}");
        assert!(!reason.ends_with('.'), "{reason}");
    }
}

/// A feature has a record and a crash marker of its own: a failed `Scatter` compile is stored
/// against the scattering feature, not against the class or the other features.
#[test]
fn feature_keys_are_separate_from_class_and_from_each_other() {
    let mut keys = Vec::new();
    for class in [ISOTROPIC_CLASS, UNIAXIAL_CLASS, BIAXIAL_CLASS] {
        keys.push(unit_adapter_key(&facts(), "141", 7_u64, class));
        for feature in KernelFeature::ALL {
            let unit = feature_unit(class, feature).expect("feature unit");
            keys.push(unit_adapter_key(&facts(), "141", 7_u64, unit));
        }
    }
    keys.push(whitted_adapter_key(&facts(), "141", "7"));
    let mut distinct = keys.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), keys.len(), "every unit has its own key");
    for key in &keys {
        assert!(key.starts_with("pleochroma.admission."), "{key}");
    }
    // A class unit's key is the class key; the feature key is the class key's text plus a tag.
    assert_eq!(
        unit_adapter_key(&facts(), "141", 7_u64, UNIAXIAL_CLASS),
        class_adapter_key(&facts(), "141", 7_u64, UNIAXIAL_CLASS)
    );
    let scatter = feature_unit(ISOTROPIC_CLASS, KernelFeature::Scattering).expect("feature unit");
    assert_eq!(
        unit_adapter_key(&facts(), "141", 7_u64, scatter),
        adapter_key(
            &facts(),
            "141",
            format!("7:c1:p{BROWSER_PIPELINE_VARIANT}:fscatter")
        )
    );
    // The browser major version is part of every key, so a Chrome update re-tests them all.
    assert_ne!(
        unit_adapter_key(&facts(), "141", 7_u64, scatter),
        unit_adapter_key(&facts(), "142", 7_u64, scatter)
    );
}

/// A record made for the earlier, unsplit variant (`:p1`, whose class record covered `Scatter`)
/// is never read.
#[test]
fn the_record_variant_was_raised_for_the_split() {
    const { assert!(BROWSER_PIPELINE_VARIANT >= 2) };
    let key = class_adapter_key(&facts(), "141", 7_u64, ISOTROPIC_CLASS);
    assert_ne!(key, adapter_key(&facts(), "141", "7:c1:p1"));
}

#[test]
fn the_soft_compile_limit_covers_the_measured_slow_kernels_and_stays_below_the_hard_one() {
    // The slowest single kernel measured on Chrome 156 / RDNA2 was Scatter at 11 s.
    const { assert!(COMPILE_SOFT_MS >= 11_000) };
    assert_eq!(COMPILE_SOFT_MS, 15_000);
    const { assert!(COMPILE_SOFT_MS < COMPILE_HARD_MS) };
    const { assert!(COMPILE_HARD_MS < STAGE_DEADLINE_MS) };
}

#[test]
fn the_worker_ledger_remembers_kernels_per_kind() {
    let mut ledger = CompiledKernels::default();
    assert!(!ledger.contains(ISOTROPIC_CLASS, "Tail"));
    ledger.record(ISOTROPIC_CLASS, "Tail");
    ledger.record(browser_pipeline_class(UNIAXIAL_CLASS), "Scatter");
    assert!(ledger.contains(ISOTROPIC_CLASS, "Tail"));
    // A class value with feature bits and a feature unit id both reach their kind's entry.
    assert!(ledger.contains(browser_pipeline_class(ISOTROPIC_CLASS), "Tail"));
    assert!(ledger.contains(UNIAXIAL_CLASS, "Scatter"));
    assert!(!ledger.contains(ISOTROPIC_CLASS, "Scatter"));
    assert!(!ledger.contains(BIAXIAL_CLASS, "Tail"));
    assert_eq!(
        ledger.missing(ISOTROPIC_CLASS, ["Tail", "Scatter", "Finalize"]),
        vec!["Scatter", "Finalize"]
    );
    assert_eq!(ledger.missing(ISOTROPIC_CLASS, ["Tail"]), [] as [&str; 0]);
    ledger.clear();
    assert_eq!(ledger, CompiledKernels::default());
}

/// Compiling the base set of a class leaves a scattering stone short of exactly the scattering
/// kernels: the Worker's ledger and the stone's needs agree on what is missing.
#[test]
fn a_base_set_compile_leaves_a_scattering_stone_missing_only_its_feature_kernels() {
    let mut ledger = CompiledKernels::default();
    for kernel in kernels_for_class(ISOTROPIC_CLASS) {
        ledger.record(ISOTROPIC_CLASS, kernel);
    }
    let needs = scene_needs(&scattering_spec("Hazy Diamond")).expect("resolves");
    let wanted: Vec<&str> = kernels_for_class(needs.class)
        .iter()
        .copied()
        .chain(
            needs
                .features
                .iter()
                .flat_map(|feature| feature.kernels().iter().copied()),
        )
        .collect();
    assert_eq!(
        ledger.missing(needs.class, wanted.iter().copied()),
        vec!["Scatter"]
    );
    for kernel in KernelFeature::Scattering.kernels() {
        ledger.record(needs.class, kernel);
    }
    assert_eq!(
        ledger.missing(needs.class, wanted.iter().copied()),
        [] as [&str; 0]
    );
}

#[test]
fn feature_compile_texts_say_which_part_compiles() {
    assert_eq!(
        feature_compile_label(KernelFeature::Scattering, ISOTROPIC_CLASS, 0, 1),
        "Compiling the scattering kernels"
    );
    assert_eq!(
        feature_compile_label(KernelFeature::Frosted, UNIAXIAL_CLASS, 0, 1),
        "Compiling the frosted-facet kernels for uniaxial stones"
    );
    // A feature with several kernels shows the count.
    assert_eq!(
        feature_compile_label(KernelFeature::ScatterNee, BIAXIAL_CLASS, 1, 2),
        "Compiling the HDR scattering kernels (1/2) for biaxial stones"
    );
    assert_eq!(
        feature_passed_text(KernelFeature::Scattering, ISOTROPIC_CLASS, 9_500.0),
        "GPU scattering kernels compiled (total 9.5 s)"
    );
    assert_eq!(
        feature_passed_text(KernelFeature::Frosted, UNIAXIAL_CLASS, 1_300.0),
        "GPU frosted-facet kernels compiled for uniaxial stones (total 1.3 s)"
    );
}
