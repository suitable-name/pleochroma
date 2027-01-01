//! Family-weighted comparison of two diagnostic cohorts at the same frozen policy.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchedContract {
    pub weights: String,
    pub policy: String,
    pub horizon: usize,
    pub stall_limit: usize,
    pub fidelity: String,
    pub environment: String,
    pub source_material: String,
    pub target_material: String,
    pub lighting: String,
    pub shape_target: String,
    pub objective_weights: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FamilySample {
    pub family: i64,
    pub entry: usize,
    pub contract: Option<MatchedContract>,
    pub drop: Option<f64>,
    pub steps: usize,
    pub evaluations: usize,
    pub failure: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchedPair {
    pub seed: u64,
    pub train: FamilySample,
    pub held_out: FamilySample,
    pub difference: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MatchedDiagnostic {
    pub model: String,
    pub pairs: Vec<MatchedPair>,
    pub available_train: usize,
    pub available_held_out: usize,
    pub independent_train: usize,
    pub independent_held_out: usize,
    pub missing_train: usize,
    pub missing_held_out: usize,
    pub difference: Option<f64>,
    pub cluster_standard_error: Option<f64>,
    pub unavailable_reason: Option<String>,
}

impl MatchedDiagnostic {
    pub(crate) fn unavailable(model: String, reason: impl Into<String>) -> Self {
        Self {
            model,
            unavailable_reason: Some(reason.into()),
            ..Self::default()
        }
    }

    pub(crate) fn reduce(model: String, mut pairs: Vec<MatchedPair>) -> Self {
        let train: BTreeSet<_> = pairs.iter().map(|p| p.train.family).collect();
        let held_out: BTreeSet<_> = pairs.iter().map(|p| p.held_out.family).collect();
        let independent = train.is_disjoint(&held_out)
            && train.len() == pairs.len()
            && held_out.len() == pairs.len();
        let enough = train.len().min(held_out.len()) >= crate::runner::MIN_GAP_DESIGNS;
        let mut missing_train = 0;
        let mut missing_held_out = 0;
        let mut unmatched = false;
        for pair in &mut pairs {
            let train_drop = pair.train.drop.filter(|drop| drop.is_finite());
            let held_out_drop = pair.held_out.drop.filter(|drop| drop.is_finite());
            missing_train += usize::from(train_drop.is_none());
            missing_held_out += usize::from(held_out_drop.is_none());
            let matching = pair.train.contract.as_ref().is_some_and(|contract| {
                contract.weights == model && pair.held_out.contract.as_ref() == Some(contract)
            });
            unmatched |= train_drop.is_some() && held_out_drop.is_some() && !matching;
            pair.difference = train_drop
                .zip(held_out_drop)
                .filter(|_| matching)
                .map(|(train, held_out)| train - held_out);
        }
        let reason = if !independent {
            Some("family coverage overlaps or repeats")
        } else if !enough {
            Some("too few independent families in one or both splits")
        } else if missing_train > 0 || missing_held_out > 0 {
            Some("sampled score pairs are incomplete")
        } else if unmatched {
            Some("frozen weights or episode conditions differ")
        } else {
            None
        };
        let (difference, cluster_standard_error) = if reason.is_none() {
            let n = pairs.len() as f64;
            let mean = pairs.iter().filter_map(|pair| pair.difference).sum::<f64>() / n;
            let square_error = pairs
                .iter()
                .filter_map(|pair| pair.difference)
                .map(|difference| (difference - mean).powi(2))
                .sum::<f64>();
            (Some(mean), Some((square_error / (n * (n - 1.0))).sqrt()))
        } else {
            (None, None)
        };
        Self {
            model,
            pairs,
            available_train: train.len(),
            available_held_out: held_out.len(),
            independent_train: train.len(),
            independent_held_out: held_out.len(),
            missing_train,
            missing_held_out,
            difference,
            cluster_standard_error,
            unavailable_reason: reason.map(str::to_owned),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs() -> Vec<MatchedPair> {
        (0..crate::runner::MIN_GAP_DESIGNS)
            .map(|i| {
                let train = FamilySample {
                    family: i64::try_from(i).unwrap_or(i64::MAX),
                    entry: i,
                    drop: Some(i as f64),
                    steps: 20,
                    evaluations: 60,
                    failure: None,
                    contract: Some(MatchedContract {
                        weights: "same".into(),
                        policy: "same".into(),
                        horizon: 20,
                        stall_limit: 8,
                        fidelity: "fast".into(),
                        environment: "same".into(),
                        source_material: "same".into(),
                        target_material: "same".into(),
                        lighting: "same".into(),
                        shape_target: "same".into(),
                        objective_weights: "same".into(),
                    }),
                };
                let mut held_out = train.clone();
                held_out.family += 100;
                MatchedPair {
                    seed: i as u64,
                    train,
                    held_out,
                    difference: None,
                }
            })
            .collect()
    }

    #[test]
    fn exact_matched_control_and_signed_family_mean() {
        let zero = MatchedDiagnostic::reduce("same".into(), pairs());
        assert_eq!(zero.difference, Some(0.0));
        assert_eq!(zero.cluster_standard_error, Some(0.0));
        let mut shifted = pairs();
        for pair in &mut shifted {
            pair.held_out.drop = pair.train.drop.map(|drop| drop + 2.0);
        }
        let shifted = MatchedDiagnostic::reduce("same".into(), shifted);
        assert_eq!(shifted.difference, Some(-2.0));
        assert!(
            shifted
                .pairs
                .iter()
                .all(|pair| pair.difference == Some(-2.0))
        );
    }

    #[test]
    fn changing_one_condition_or_one_family_refuses_the_gap() {
        let perturbations: [fn(&mut MatchedContract); 11] = [
            |contract| contract.horizon += 1,
            |contract| contract.stall_limit += 1,
            |contract| contract.policy.push('x'),
            |contract| contract.environment.push('x'),
            |contract| contract.fidelity.push('x'),
            |contract| contract.weights.push('x'),
            |contract| contract.source_material.push('x'),
            |contract| contract.target_material.push('x'),
            |contract| contract.lighting.push('x'),
            |contract| contract.shape_target.push('x'),
            |contract| contract.objective_weights.push('x'),
        ];
        for change in perturbations {
            let mut data = pairs();
            change(data[0].held_out.contract.as_mut().unwrap());
            assert!(
                MatchedDiagnostic::reduce("same".into(), data)
                    .difference
                    .is_none()
            );
        }
        let mut data = pairs();
        data[0].held_out.drop = None;
        let missing = MatchedDiagnostic::reduce("same".into(), data);
        assert_eq!(missing.missing_held_out, 1);
        assert!(missing.difference.is_none());
        let mut data = pairs();
        data[0].held_out.family = data[0].train.family;
        assert!(
            MatchedDiagnostic::reduce("same".into(), data)
                .difference
                .is_none()
        );
        let mut data = pairs();
        data.pop();
        assert!(
            MatchedDiagnostic::reduce("same".into(), data)
                .difference
                .is_none()
        );
    }
}
