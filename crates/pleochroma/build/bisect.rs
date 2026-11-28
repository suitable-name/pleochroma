//! The `PLEOCHROMA_WGSL_BISECT` diagnostic reverts of the generated transport shaders: the patch
//! table, the key parsing and the report.

/// Diagnostic reverts for bisecting a GPU-only fault: a driver returns values near 1e38 for
/// uniaxial stones while every per-function check passes.
///
/// `PLEOCHROMA_WGSL_BISECT` is a comma list of the keys below (or `all`). Each key replaces
/// one bounce-path computation with a simpler form or switches a feature off. For a stone
/// without e-ray curves, surface roughness, abraded edges or inclusions, some reverts are
/// numerically equivalent. A changed result helps locate sensitive code generation; it does
/// not prove a driver defect. Other switches change the estimator, so they are not valid
/// production fixes. Unset, the shaders are untouched. The event-wavefront kernel-set hash
/// moves with any revert, so its pin test fails in a bisect build.
pub const BISECT_PATCHES: &[(&str, &str, &str)] = &[
    // 08a: the hero's walk-off index from the e-ray curve -> the constant offset.
    (
        "ne_hero",
        "        n_e_hero = n_e_hero_seed;",
        "        n_e_hero = n_o_hero + birefringence_delta;",
    ),
    // 08d: the uniaxial entry arm's per-channel n_e -> the constant offset.
    (
        "ne_entry",
        "let n_e_eff_k = n_e_raw_ch[k];",
        "let n_e_eff_k = n_o_k + birefringence_delta;",
    ),
    // 08e: the generic arm's per-channel n_e -> the constant offset.
    (
        "ne_generic",
        "let n_e_k = idx.n_e_raw_ch[k];",
        "let n_e_k = n_o_hoisted[k] + birefringence_delta;",
    ),
    // 08f: no surface-finish correction after the four non-frosted arms.
    (
        "finish",
        "    surface_finish_event(s, h, rc, bounce, seed0);",
        "",
    ),
    // 08c: `surface_begin` returns the facet word and normal unchanged (no edge band, no halo).
    (
        "begin",
        "if (surf_is_ground(word)) {",
        "if (surf_is_ground(word) || true) {",
    ),
    // 02/08a/09: the biaxial per-axis curves are never read.
    ("curves", "material.biaxial_curves.types.z != 0u,", "false,"),
    // 08b: the zoned oriented estimator (5 zones x 8 channels of local arrays, a 48-step
    // bisection) is never called by a zoned stone without a domain structure; neutral for a stone
    // without zones. (A zoned stone WITH a structure reaches the estimator through
    // `bounce_scatter_sample_zoned_bragg`; `bragg_zoned` switches that route off.)
    (
        "ori_zoned",
        "            sc = bounce_scatter_sample_zoned(s, h, rc, m, bounce, seed0, &local_stokes, &local_path_pdf);",
        "            sc.scattered = 0u;",
    ),
    // 08b: a zoned stone with a domain structure takes the plain zoned estimator, without the
    // Bragg tracker on top, so the structure is inert; neutral for a stone without zones or
    // without a structure.
    (
        "bragg_zoned",
        "        if (zoned_structure) {",
        "        if (false) {",
    ),
    // 08b: the Bragg delta tracker is never called; neutral for a stone without a domain
    // structure.
    (
        "bragg",
        "        if (material.inclusions.header.y != 0u) {",
        "        if (false) {",
    ),
    // 08b: no oriented inclusions or Bragg structure (all their code becomes unreachable).
    (
        "oriented",
        "return ORIENTED_INCLUSIONS && (material.inclusions.header.x > 0u || material.inclusions.header.y != 0u);",
        "return false;",
    ),
    // 08b: no scattering-point NEE and no MIS carry; the phase-sampled
    // continuation alone at full weight (still unbiased: measures the continuation).
    (
        "nee_hg_off",
        "params.env_mode == 2u && scatter_nee_structure_free()) {",
        "false) {",
    ),
    // 08b: the scattering-point NEE deposits, but the continuation keeps full weight (biased
    // high by exactly the NEE share: with `nee_hg_off` it measures the NEE deposit).
    (
        "nee_carry_off",
        "    (*s).pending_light_mis = mis_phase;",
        "    (*s).pending_light_mis = 0.0;",
    ),
];

/// Applies the `PLEOCHROMA_WGSL_BISECT` reverts (see [`BISECT_PATCHES`]) to `text`. Every
/// requested key must match somewhere in the generated shaders; `bisect_report` checks that.
pub fn bisect(text: &str, keys: &[String], hits: &mut [usize]) -> String {
    let mut out = text.to_owned();
    for (i, (key, anchor, replacement)) in BISECT_PATCHES.iter().enumerate() {
        if keys.iter().any(|k| k == key || k == "all") {
            hits[i] += out.matches(anchor).count();
            out = out.replace(anchor, replacement);
        }
    }
    out
}

/// The requested bisect keys; unknown keys fail the build.
pub fn bisect_keys() -> Vec<String> {
    let keys: Vec<String> = std::env::var("PLEOCHROMA_WGSL_BISECT")
        .unwrap_or_default()
        .split(',')
        .map(|k| k.trim().to_owned())
        .filter(|k| !k.is_empty())
        .collect();
    for key in &keys {
        assert!(
            key == "all" || BISECT_PATCHES.iter().any(|(k, _, _)| k == key),
            "PLEOCHROMA_WGSL_BISECT: unknown key {key:?}; known: all, {}",
            BISECT_PATCHES
                .iter()
                .map(|(k, _, _)| *k)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    keys
}

/// Prints what the bisect build changed and fails the build when a requested revert matched
/// nothing (the shader text moved; the list above needs updating).
pub fn bisect_report(keys: &[String], hits: &[usize]) {
    if keys.is_empty() {
        return;
    }
    for (i, (key, _, _)) in BISECT_PATCHES.iter().enumerate() {
        if keys.iter().any(|k| k == key || k == "all") {
            println!(
                "cargo:warning=WGSL bisect: {key} reverted at {} site(s)",
                hits[i]
            );
            assert!(hits[i] > 0, "WGSL bisect: {key} matched no shader text");
        }
    }
}
