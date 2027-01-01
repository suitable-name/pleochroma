//! The observation of the core's current state: what [`EnvCore`] tells the policy.
//!
//! One further `impl` block of the core (see [`super::common`]): [`EnvCore::observation`]
//! measures every tier and global feature of [`GemstoneObservation`] from the current design,
//! its evaluation and the episode's settings. The feature meanings and their order in the
//! tokens are the contract of [`super::observation`]; nothing is normalised here.

use super::{
    common::{EnvCore, LiveTierGeometry, girdle_ratio},
    features::{absorption_summary, orbit_harmonics},
    material_features::MaterialFeatures,
    moves::{MAX_SAFE_CANDIDATE_ANGLE_DEG, MIN_SAFE_CANDIDATE_ANGLE_DEG},
    observation::{
        GemstoneObservation, GlobalFeature, TierFeature, azimuth_sin_cos, objective_coefficients,
    },
};
use pleochroma::geometry::meet_solver::{Block, MeetConstraint, classify_blocks};
use pleochroma_cut_core::{
    ResolvedMaterial, design::is_horizontal_angle, optimize::ObjectiveFidelity,
};

/// The exact f32 action window and mask represented in a policy token.
#[derive(Debug, Clone, Copy)]
pub(super) struct PolicyCoordinate {
    /// Minimum signed angle represented by the token.
    pub(super) min: f32,
    /// Maximum signed angle represented by the token.
    pub(super) max: f32,
    /// Whether the policy may supply a nonzero action at the current angle.
    pub(super) mobile: bool,
    /// Whether the tier is horizontal or beyond the safe movable range.
    pub(super) flat: bool,
    /// Inclusive physical limits, before conversion to policy tokens.
    pub(super) physical: (f64, f64),
}

pub(super) fn policy_coordinate(
    angle: f64,
    free: bool,
    requested: Option<(f64, f64)>,
    max_step_deg: f64,
) -> PolicyCoordinate {
    let flat = !angle.is_finite()
        || is_horizontal_angle(angle)
        || angle.abs() >= MAX_SAFE_CANDIDATE_ANGLE_DEG;
    if flat {
        return PolicyCoordinate {
            min: 0.0,
            max: 0.0,
            flat,
            mobile: false,
            physical: (angle, angle),
        };
    }
    let steepest = MAX_SAFE_CANDIDATE_ANGLE_DEG.next_down();
    let shallowest = MIN_SAFE_CANDIDATE_ANGLE_DEG;
    let (safe_lo, safe_hi) = if angle.is_sign_negative() {
        (-steepest, -shallowest)
    } else {
        (shallowest, steepest)
    };
    let (user_lo, user_hi) = requested.unwrap_or((safe_lo, safe_hi));
    let physical = (safe_lo.max(user_lo), safe_hi.min(user_hi));
    let (lo, hi) = physical;
    let mut min = lo as f32;
    let mut max = hi as f32;
    if lo > hi {
        (min, max) = (0.0, 0.0);
    } else {
        if f64::from(min) < lo {
            min = min.next_up();
        }
        if f64::from(max) > hi {
            max = max.next_down();
        }
    }
    let represented = angle as f32;
    let contains_angle = (lo..=hi).contains(&angle);
    if contains_angle {
        // Keep the represented current angle at rest even when it rounds just
        // outside an authored endpoint. Any other represented point is in bounds.
        min = min.min(represented);
        max = max.max(represented);
    }
    let moves_down = min < represented && (angle - max_step_deg).max(lo) < angle;
    let moves_up = max > represented && (angle + max_step_deg).min(hi) > angle;
    if requested.is_none() {
        // Keep the standard token envelope. The physical limit and the mobility
        // calculation above still exclude the strict vertical boundary.
        (min, max) = if angle.is_sign_negative() {
            (-(MAX_SAFE_CANDIDATE_ANGLE_DEG as f32), -1.0)
        } else {
            (1.0, MAX_SAFE_CANDIDATE_ANGLE_DEG as f32)
        };
    }
    PolicyCoordinate {
        min,
        max,
        flat,
        mobile: free && contains_angle && (moves_down || moves_up),
        physical,
    }
}

impl EnvCore {
    /// Mobility window of one tier, shared by the policy and the teacher. Builds no geometry.
    pub(super) fn policy_coordinate(&self, index: usize) -> PolicyCoordinate {
        self.space.coordinate(&self.current_design, index)
    }

    /// Describes the current state. `source` is the material the design was authored for,
    /// `target` the one the stone is judged in (the same for the optimizer).
    pub(super) fn observation(
        &self,
        source: &ResolvedMaterial,
        target: &ResolvedMaterial,
        source_features: &MaterialFeatures,
        target_features: &MaterialFeatures,
    ) -> GemstoneObservation {
        let target_crit = target.critical_angle_deg as f32;
        let blocks = classify_blocks(&self.current_design.meet_tier_inputs());
        let max_mast = self
            .current_eval
            .masts
            .iter()
            .fold(0.0_f64, |max, mast| max.max(mast.abs()));
        GemstoneObservation {
            tiers: self.observation_tiers(&blocks, target_crit, max_mast),
            global: self.observation_global(
                source,
                target,
                source_features,
                target_features,
                target_crit,
            ),
        }
    }

    fn observation_tiers(
        &self,
        blocks: &[Block],
        target_crit: f32,
        max_mast: f64,
    ) -> Vec<TierFeature> {
        (0..self.current_design.tiers.len())
            .map(|index| self.observation_tier(index, blocks, target_crit, max_mast))
            .collect()
    }

    fn observation_tier(
        &self,
        index: usize,
        blocks: &[Block],
        target_crit: f32,
        max_mast: f64,
    ) -> TierFeature {
        let design = &self.current_design;
        let eval = &self.current_eval;
        let tier = &design.tiers[index];
        let tier_count = design.tiers.len() as f32;
        let angle = tier.angle_deg as f32;
        // The base and the current design have the same tiers (a step only moves
        // angles and masts), so the base tier at `index` always exists.
        let base_angle = self.base_design.tiers[index].angle_deg as f32;
        let (azimuth_sin, azimuth_cos) = azimuth_sin_cos(
            tier.indices.first().copied(),
            design.meta.gear_teeth,
            design.meta.gear_index_offset,
            design.cheater_offset_deg(index).unwrap_or(0.0),
        );
        let block = match blocks.get(index).copied() {
            Some(Block::Crown) => 1.0_f32,
            Some(Block::Pavilion) => -1.0,
            _ => 0.0,
        };
        let coordinate = self.policy_coordinate(index);
        let (min_angle_deg, max_angle_deg) = (coordinate.min, coordinate.max);
        let (flat, mobile) = (coordinate.flat, coordinate.mobile);
        let mast = match eval.masts.get(index) {
            Some(mast) if max_mast > 0.0 => (mast.abs() / max_mast) as f32,
            _ => 0.0,
        };
        let (orbit_sin_2, orbit_cos_2, orbit_sin_4, orbit_cos_4) = orbit_harmonics(design, index);
        let live = eval
            .live_tier_geometry
            .get(index)
            .copied()
            .unwrap_or_default();
        let centroid = live_centroid(live, self.base_eval.width_axis.unwrap_or(0.0));
        TierFeature {
            angle_normalized: angle / 90.0,
            angle_deg: angle,
            base_angle_deg: base_angle,
            orbit_count: tier.indices.len().max(1) as u32,
            block_type: block,
            is_pinned: flag(!mobile),
            is_flat: flag(flat),
            critical_margin_deg: if block < 0.0 {
                angle.abs() - target_crit
            } else {
                0.0
            },
            mast,
            min_angle_deg,
            max_angle_deg,
            index_frac: index as f32 / tier_count,
            azimuth_sin,
            azimuth_cos,
            is_mobile: flag(mobile),
            orbit_sin_2,
            orbit_cos_2,
            orbit_sin_4,
            orbit_cos_4,
            live_area_fraction: live.area_fraction,
            live_centroid_x: centroid[0],
            live_centroid_y: centroid[1],
            live_centroid_z: centroid[2],
            geometry_available: flag(live.available),
            constraint_kind: match &tier.constraint {
                MeetConstraint::MeetExisting => 0.0,
                MeetConstraint::MeetNamed(_) => 0.5,
                MeetConstraint::ScaleReference(_) => 1.0,
            },
            relation_driven: flag(design.is_tier_driven(index)),
            target_driven: flag(design.tier_target(index).is_some()),
            design: self
                .space
                .tier_features(index, eval.masts[index], &tier.constraint),
        }
    }

    fn observation_global(
        &self,
        source: &ResolvedMaterial,
        target: &ResolvedMaterial,
        source_features: &MaterialFeatures,
        target_features: &MaterialFeatures,
        target_crit: f32,
    ) -> GlobalFeature {
        let eval = &self.current_eval;
        GlobalFeature {
            design: self
                .space
                .global_features(eval.width_axis, self.base_eval.width_axis),
            refractive_index: source.n_d as f32,
            target_refractive_index: target.n_d as f32,
            critical_angle_deg: source.critical_angle_deg as f32,
            target_critical_angle_deg: target_crit,
            dispersion: target.gem.dispersion.evaluate(486.1)
                - target.gem.dispersion.evaluate(656.3),
            windowing_pct: eval.components.windowing_pct,
            extinction_pct: eval.components.extinction_pct,
            tilt_brilliance_pct: eval.components.tilt_brilliance_pct,
            yield_pct: eval.yield_pct.unwrap_or(0.0),
            table_pct: eval.table_percent.unwrap_or(0.0) as f32,
            crown_to_pavilion_ratio: eval.crown_to_pavilion.unwrap_or(0.0) as f32,
            min_girdle_ratio: girdle_ratio(self.base_eval.girdle_thickness, eval.girdle_thickness),
            best_score_so_far: self.best_score,
            progress_ratio: self.step_count as f32 / self.settings.max_steps as f32,
            base_score: self.base_eval.score,
            weight_fractions: objective_coefficients(
                &self.settings.weights,
                eval.yield_pct.is_some(),
                self.settings
                    .shape_target
                    .map_or(0.0, |target| target.weight),
            ),
            task_kind: self.settings.task_kind,
            tone_lighter_loss_pct: eval.tone_lighter_loss_pct.unwrap_or(0.0),
            tone_deeper_loss_pct: eval.tone_deeper_loss_pct.unwrap_or(0.0),
            shape_distance_pct: if eval.shape_distance_pct.is_finite() {
                eval.shape_distance_pct
            } else {
                0.0
            },
            shape_target_table_pct: self
                .settings
                .shape_target
                .and_then(|t| t.table_percent)
                .unwrap_or(0.0) as f32,
            shape_target_ratio: self
                .settings
                .shape_target
                .and_then(|t| t.crown_to_pavilion)
                .unwrap_or(0.0) as f32,
            shape_weight: self.settings.shape_target.map_or(0.0, |t| t.weight),
            probe_scale_deg: self.settings.probe_scale_deg as f32,
            action_step_deg: self.settings.max_step_deg as f32,
            fidelity: flag(self.settings.fidelity == ObjectiveFidelity::Full),
            yield_available: flag(eval.yield_pct.is_some()),
            shape_target_available: flag(self.settings.shape_target.is_some()),
            absorption_450: absorption_summary(&target.gem, 450.0),
            absorption_550: absorption_summary(&target.gem, 550.0),
            absorption_650: absorption_summary(&target.gem, 650.0),
            absorption_path_scale: target.gem.absorption_path_scale
                * eval.width_axis.unwrap_or(0.0) as f32,
            scattering_sigma_s: target.gem.scattering_sigma_s,
            lighting_index: self.settings.lighting.index() as f32 / 14.0,
            // Layout-reserved constant: every environment measures tone (the objective
            // wraps the losses in `Some`), so availability never varies here.
            tone_available: 1.0,
            source_material: source_features.clone(),
            target_material: target_features.clone(),
            shape_table_available: flag(
                self.settings
                    .shape_target
                    .is_some_and(|target| target.table_percent.is_some()),
            ),
            shape_ratio_available: flag(
                self.settings
                    .shape_target
                    .is_some_and(|target| target.crown_to_pavilion.is_some()),
            ),
            min_girdle_keep_ratio: self.settings.min_girdle_ratio,
        }
    }
}

const fn flag(value: bool) -> f32 {
    if value { 1.0 } else { 0.0 }
}

fn live_centroid(live: LiveTierGeometry, width: f64) -> [f32; 3] {
    if live.available && width > 0.0 {
        [
            (live.centroid[0] / width) as f32,
            (live.centroid[1] / width) as f32,
            (live.centroid[2] / width) as f32,
        ]
    } else {
        [0.0; 3]
    }
}

#[cfg(test)]
mod tests {
    use crate::env::{
        ContinuousTierAction, EnvError, GemstoneRlEnv, MOBILITY_INDEX, OptimizerEnv,
        OptimizerEnvConfig, RetargetEnv, RetargetEnvConfig, TierProbe, test_fixtures::sapphire,
    };
    use pleochroma_cut_core::Design;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn a_fixed_angle_bound_stays_context_but_is_not_an_action_coordinate() {
        let design = Design::concave_fixture();
        let fixed = 2;
        let angle = design.tiers[fixed].angle_deg;
        let env = OptimizerEnv::new(
            design,
            OptimizerEnvConfig {
                angle_bounds: BTreeMap::from([(fixed, (angle, angle))]),
                ..OptimizerEnvConfig::default()
            },
        )
        .expect("the fixed bound contains the current tier");
        let observation = env.build_observation();
        let tier = &observation.tiers[fixed];
        assert_eq!(tier.min_angle_deg, tier.max_angle_deg);
        assert_eq!(tier.is_mobile, 0.0);
        assert_eq!(tier.is_pinned, 1.0);
        assert!(!observation.free_tier_mask()[fixed]);
        assert_eq!(observation.tier_tokens()[fixed][MOBILITY_INDEX], 0.0);
        assert!(observation.free_tier_mask().into_iter().any(|free| free));
        assert_eq!(env.probe_tier(fixed, 0.25), TierProbe::default());
    }

    #[test]
    fn bounds_that_collapse_in_f32_cannot_receive_teacher_targets() {
        let design = Design::concave_fixture();
        let fixed = 2;
        let angle = design.tiers[fixed].angle_deg;
        let env = OptimizerEnv::new(
            design,
            OptimizerEnvConfig {
                angle_bounds: BTreeMap::from([(fixed, (angle - 1e-10, angle + 1e-10))]),
                ..OptimizerEnvConfig::default()
            },
        )
        .expect("narrow represented bound");
        let observation = env.build_observation();
        assert_eq!(
            observation.tiers[fixed].min_angle_deg,
            observation.tiers[fixed].max_angle_deg
        );
        assert!(!observation.free_tier_mask()[fixed]);
        assert_eq!(env.probe_tier(fixed, 0.25), TierProbe::default());
        let label = env.teacher_label(0.25, &[1.0]);
        assert!(label.tiers[fixed].is_none());
        if let Some(raw) = label.action_target {
            assert_eq!(raw[fixed], 0.0);
        }
    }

    #[test]
    fn only_a_fixed_clipped_or_collapsed_coordinate_refuses_construction() {
        let design = Design::concave_fixture();
        let tier = 2;
        let angle = design.tiers[tier].angle_deg;
        for bounds in [(angle, angle), (90.0, 91.0), (angle - 1e-10, angle + 1e-10)] {
            let only_tiers = Some(BTreeSet::from([tier]));
            let angle_bounds = BTreeMap::from([(tier, bounds)]);
            let optimizer = OptimizerEnvConfig {
                only_tiers: only_tiers.clone(),
                angle_bounds: angle_bounds.clone(),
                ..OptimizerEnvConfig::default()
            };
            let mut retarget = RetargetEnvConfig::new_with_target(sapphire());
            retarget.only_tiers = only_tiers;
            retarget.angle_bounds = angle_bounds;
            assert!(matches!(
                OptimizerEnv::new(design.clone(), optimizer),
                Err(EnvError::NoMovableTiers)
            ));
            assert!(matches!(
                RetargetEnv::new(design.clone(), retarget),
                Err(EnvError::NoMovableTiers)
            ));
        }

        let tiny_step = OptimizerEnvConfig {
            max_step_deg: 1e-25,
            ..OptimizerEnvConfig::default()
        };
        assert!(matches!(
            OptimizerEnv::new(design, tiny_step),
            Err(EnvError::NoMovableTiers)
        ));
    }

    #[test]
    fn fixed_tiers_stay_out_of_a_mixed_design_and_one_sided_actions_clip_at_the_base() {
        let design = Design::concave_fixture();
        let fixed = 1;
        let movable = 2;
        let fixed_angle = design.tiers[fixed].angle_deg;
        let angle = design.tiers[movable].angle_deg;
        let mut env = OptimizerEnv::new(
            design,
            OptimizerEnvConfig {
                only_tiers: Some(BTreeSet::from([fixed, movable])),
                angle_bounds: BTreeMap::from([
                    (fixed, (fixed_angle, fixed_angle)),
                    (movable, (angle, angle + 0.1)),
                ]),
                ..OptimizerEnvConfig::default()
            },
        )
        .expect("one sided interval has a legal move");
        assert_eq!(env.free_tier_indices(), &[movable]);
        let obs = env.build_observation();
        assert!(!obs.free_tier_mask()[fixed]);
        assert!(obs.free_tier_mask()[movable]);
        assert_eq!(env.probe_tier(fixed, 0.03), TierProbe::default());

        let mut deltas = vec![0.0; obs.tiers.len()];
        deltas[fixed] = 0.1;
        deltas[movable] = -0.02;
        let wrong_side = env.step(&ContinuousTierAction::new(deltas.clone()));
        assert!(wrong_side.info.unchanged);
        assert_eq!(wrong_side.info.evaluations, 0);
        deltas[movable] = 0.02;
        let legal = env.step(&ContinuousTierAction::new(deltas));
        assert_eq!(legal.info.evaluations, 1, "{legal:?}");
        assert_eq!(
            env.current_design().tiers[fixed].angle_deg.to_bits(),
            fixed_angle.to_bits()
        );
    }

    #[test]
    fn a_current_angle_that_rounds_to_the_vertical_limit_can_still_move_inward() {
        use crate::model::GemstoneSetAttentionNetwork;

        let env = crate::env::test_fixtures::fixture_env();
        for sign in [-1.0, 1.0] {
            let angle = sign * super::MAX_SAFE_CANDIDATE_ANGLE_DEG.next_down();
            let coordinate = super::policy_coordinate(angle, true, None, 0.1);
            assert!(coordinate.mobile);
            let mut tier = env.build_observation().tiers[2].clone();
            tier.angle_deg = angle as f32;
            tier.min_angle_deg = coordinate.min;
            tier.max_angle_deg = coordinate.max;
            tier.is_mobile = 1.0;
            let mut inward = ContinuousTierAction::new(vec![-sign * 0.01]);
            GemstoneSetAttentionNetwork::project_actions(&mut inward, &[tier.clone()], 0.0, 0.1);
            assert_eq!(inward.deltas_deg, [-sign * 0.01]);
            let mut outward = ContinuousTierAction::new(vec![sign * 0.01]);
            GemstoneSetAttentionNetwork::project_actions(&mut outward, &[tier], 0.0, 0.1);
            assert_eq!(outward.deltas_deg, [0.0]);
        }
    }

    #[test]
    fn outside_window_tiers_remain_context_without_automatic_motion() {
        for angle in [-0.5, 0.5] {
            let coordinate = super::policy_coordinate(angle, true, None, 1.0);
            assert!(!coordinate.flat);
            assert!(!coordinate.mobile);
        }
        assert!(!super::policy_coordinate(20.0, true, Some((21.0, 22.0)), 1.0).mobile);
        assert!(!super::policy_coordinate(20.0, false, None, 1.0).mobile);
        assert!(super::policy_coordinate(20.0, true, Some((20.0, 22.0)), 1.0).mobile);
        assert!(super::policy_coordinate(20.0, true, Some((18.0, 20.0)), 1.0).mobile);
    }
}
