//! What the tests of the search stages share: a run's starting state, built with the same
//! functions [`optimize_design_with`](super::optimize_design_with) uses.

use super::{
    Baseline, OptimizeConfig, SearchHooks, search_context, search_space, stages::baseline_report,
};
use crate::{
    design::{Design, tier_hinge_points},
    optimize::{OptimizeOptions, candidate::SearchContext, space::SearchSpace},
};
use pleochroma::optics::materials::GemMaterial;
use std::sync::atomic::AtomicBool;

/// The request that frees every tier of `design` with a hinge.
pub(super) fn anchored_options(design: &Design) -> OptimizeOptions {
    let solved = design.solve().expect("the design solves");
    OptimizeOptions {
        vary_anchored: true,
        anchor_hinges: tier_hinge_points(design, &solved),
        ..OptimizeOptions::default()
    }
}

/// The starting state of one run over a design.
pub(super) struct Rig {
    pub(super) design: Design,
    pub(super) material: GemMaterial,
    pub(super) config: OptimizeConfig,
    pub(super) options: OptimizeOptions,
    pub(super) baseline: Baseline,
    pub(super) space: SearchSpace,
}

impl Rig {
    /// The state of a run over `design` in diamond.
    pub(super) fn new(design: Design, config: OptimizeConfig, options: OptimizeOptions) -> Self {
        let material = GemMaterial::diamond();
        let baseline = baseline_report(
            &design,
            &material,
            &config,
            &options,
            &SearchHooks::default(),
        )
        .expect("the start is measured");
        let space = search_space(&design, &options, &baseline);
        Self {
            design,
            material,
            config,
            options,
            baseline,
            space,
        }
    }

    /// The context every stage of the run reads.
    pub(super) fn ctx<'a>(&'a self, cancel: Option<&'a AtomicBool>) -> SearchContext<'a> {
        search_context(
            &self.design,
            &self.material,
            &self.config,
            &self.options,
            &self.baseline,
            &self.space,
            cancel,
        )
    }
}
