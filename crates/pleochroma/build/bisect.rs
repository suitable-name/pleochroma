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
        "let n_e_eff_k = IDX_N_E_RAW[k];",
        "let n_e_eff_k = n_o_k + birefringence_delta;",
    ),
    // 08e: the generic arm's per-channel n_e -> the constant offset.
    (
        "ne_generic",
        "let n_e_k = IDX_N_E_RAW[k];",
        "let n_e_k = HOIST_N_O[k] + birefringence_delta;",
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
    // 08b: the zoned oriented estimator (5 zones x 8 channels of scratch tables, a 48-step
    // bisection) is never called by a zoned stone without a domain structure; neutral for a stone
    // without zones. (A zoned stone WITH a structure reaches the estimator through
    // `bounce_scatter_sample_zoned_bragg`; `bragg_zoned` switches that route off.)
    (
        "ori_zoned",
        "            sc = bounce_scatter_sample_zoned(s, h, rc, m, bounce, seed0);",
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
        "        (*s).pending_light_mis = -mis_phase;",
        "        (*s).pending_light_mis = 0.0;",
    ),
];

#[derive(Default)]
pub struct Operations {
    pub requested: Vec<String>,
    hits: [usize; BISECT_PATCHES.len()],
}

impl Operations {
    /// Parses a comma separated `PLEOCHROMA_WGSL_BISECT` request.
    ///
    /// # Errors
    ///
    /// A message when the request names no key or a key that is not in [`BISECT_PATCHES`].
    pub fn parse(request: &str) -> Result<Self, String> {
        let mut requested: Vec<_> = request
            .split(',')
            .map(str::trim)
            .filter(|key| !key.is_empty())
            .map(str::to_owned)
            .collect();
        if requested.is_empty() && !request.trim().is_empty() {
            return Err("PLEOCHROMA_WGSL_BISECT: expected at least one key".to_owned());
        }
        requested.sort_unstable();
        requested.dedup();
        for key in &requested {
            if key != "all" && !BISECT_PATCHES.iter().any(|(known, _, _)| key == known) {
                return Err(format!("PLEOCHROMA_WGSL_BISECT: unknown key {key:?}"));
            }
        }
        if requested.iter().any(|key| key == "all") {
            requested = vec!["all".to_owned()];
        }
        Ok(Self {
            requested,
            ..Self::default()
        })
    }

    fn selects(&self, key: &str) -> bool {
        self.requested
            .iter()
            .any(|request| request == key || request == "all")
    }

    pub fn apply(&mut self, mut text: String) -> String {
        for (index, (key, anchor, replacement)) in BISECT_PATCHES.iter().enumerate() {
            if self.selects(key) {
                let hits = text.matches(anchor).count();
                if hits > 0 {
                    self.hits[index] += hits;
                    text = text.replace(anchor, replacement);
                }
            }
        }
        text
    }

    /// The applied substitutions with their hit counts, sorted by key.
    ///
    /// # Errors
    ///
    /// A message naming a requested key that matched no shader text.
    pub fn applied(&self) -> Result<Vec<(&'static str, usize)>, String> {
        let mut applied = Vec::new();
        for (index, &(key, _, _)) in BISECT_PATCHES.iter().enumerate() {
            if self.selects(key) {
                let hits = self.hits[index];
                if hits == 0 {
                    return Err(format!("WGSL bisect: {key} matched no shader text"));
                }
                applied.push((key, hits));
            }
        }
        applied.sort_unstable();
        Ok(applied)
    }
}
