//! Reproduce the dense in-place partial Fisher-Yates draw using only touched slots.

use std::collections::{HashMap, HashSet};

use super::Prng;
#[cfg(test)]
use super::draw_minibatch;

pub(super) enum Selection {
    All,
    Dense(Vec<bool>),
    Sparse(HashSet<usize>),
}

impl Selection {
    pub(super) fn include(&mut self, rows: &[usize]) {
        match self {
            Self::All => {}
            Self::Dense(members) => {
                for &row in rows {
                    members[row] = true;
                }
            }
            Self::Sparse(members) => members.extend(rows.iter().copied()),
        }
    }

    pub(super) fn visit(self, total: usize, mut visit: impl FnMut(usize)) {
        match self {
            Self::All => (0..total).for_each(visit),
            Self::Dense(members) => {
                for (index, selected) in members.into_iter().enumerate() {
                    if selected {
                        visit(index);
                    }
                }
            }
            Self::Sparse(members) => members.into_iter().for_each(visit),
        }
    }
}

pub(super) enum BoundedOrder {
    Dense(Vec<usize>),
    Sparse {
        total: usize,
        changed: HashMap<usize, usize>,
        front: Vec<usize>,
    },
}

impl BoundedOrder {
    pub(super) fn new(total: usize, batch: usize, attempts: usize) -> (Self, Selection) {
        let draws = batch.saturating_mul(attempts);
        if total <= draws.saturating_mul(2) {
            (
                Self::Dense((0..total).collect()),
                Selection::Dense(vec![false; total]),
            )
        } else {
            (
                Self::Sparse {
                    total,
                    changed: HashMap::new(),
                    front: Vec::with_capacity(batch),
                },
                Selection::Sparse(HashSet::new()),
            )
        }
    }

    pub(super) fn draw(&mut self, rng: &mut Prng, count: usize) -> &[usize] {
        match self {
            Self::Dense(order) => {
                for at in 0..count {
                    let pick = at + rng.next_index(order.len() - at);
                    order.swap(at, pick);
                }
                &order[..count]
            }
            Self::Sparse {
                total,
                changed,
                front,
            } => {
                front.clear();
                for at in 0..count {
                    let pick = at + rng.next_index(*total - at);
                    let value = changed.get(&pick).copied().unwrap_or(pick);
                    let displaced = changed.get(&at).copied().unwrap_or(at);
                    changed.insert(at, value);
                    changed.insert(pick, displaced);
                    front.push(value);
                }
                front
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_draw_and_next_rng_match_the_dense_reference() {
        for total in [1, 21, 107, 100_003] {
            let count = total.min(7);
            let attempts = 5;
            let (mut sampler, mut selected) = BoundedOrder::new(total, count, attempts);
            let mut reference: Vec<_> = (0..total).collect();
            let mut rng = Prng::new(89);
            let mut historical_rng = rng.clone();
            let mut expected = HashSet::new();
            for _ in 0..attempts {
                draw_minibatch(&mut historical_rng, &mut reference, count);
                let actual = sampler.draw(&mut rng, count);
                assert_eq!(actual, &reference[..count]);
                assert_eq!(rng, historical_rng);
                selected.include(actual);
                expected.extend(actual.iter().copied());
            }
            let mut members = HashSet::new();
            selected.visit(total, |index| {
                assert!(members.insert(index));
            });
            assert_eq!(members, expected);
            if let BoundedOrder::Sparse { changed, front, .. } = sampler {
                assert!(changed.len() <= 2 * attempts * count);
                assert_eq!(front.capacity(), count);
            }
        }
    }
}
