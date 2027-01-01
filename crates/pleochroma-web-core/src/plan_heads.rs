//! The heads of the browser's saved plans: what the Saved Plans list shows of a stored plan,
//! kept beside the plan so that the list reads no plan text.

use pleochroma_cut_core::rough_plan::saved::format::PlanFacts;
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BTreeSet};

/// The store of the heads, keyed by the plan's number.
pub const STORE_PLAN_HEADS: &str = "plan_heads";

/// What the Saved Plans list knows of a stored plan without its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanHead {
    /// The plan's number.
    pub id: u32,
    /// The plan's name.
    pub name: String,
    /// When the plan was saved, Unix seconds.
    pub created_at: i64,
    /// What the list says of the plan; `None` for a stored text that is no plan.
    pub facts: Option<PlanFacts>,
}

impl PlanHead {
    /// The one-line description, "Saved plan" without facts.
    #[must_use]
    pub fn summary(&self) -> String {
        self.facts
            .as_ref()
            .map_or_else(|| "Saved plan".to_owned(), PlanFacts::summary)
    }
}

/// The heads of the stored plans `ids`, newest first, and the plans that have none yet.
///
/// A head without a plan is left out.
#[must_use]
pub fn match_heads(ids: &[u32], heads: Vec<PlanHead>) -> (Vec<PlanHead>, Vec<u32>) {
    let stored: BTreeSet<u32> = ids.iter().copied().collect();
    let mut found: Vec<PlanHead> = heads
        .into_iter()
        .filter(|head| stored.contains(&head.id))
        .collect();
    sort_newest_first(&mut found);
    let with_head: BTreeSet<u32> = found.iter().map(|head| head.id).collect();
    let missing = ids
        .iter()
        .copied()
        .filter(|id| !with_head.contains(id))
        .collect();
    (found, missing)
}

/// The order of the list: the newest first, and of equal times the higher number.
pub fn sort_newest_first(heads: &mut [PlanHead]) {
    heads.sort_by_key(|head| (Reverse(head.created_at), Reverse(head.id)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(id: u32, name: &str, created_at: i64) -> PlanHead {
        PlanHead {
            id,
            name: name.to_owned(),
            created_at,
            facts: None,
        }
    }

    /// One listing: the stored numbers, the stored heads, the listed numbers and the missing.
    struct Listing {
        ids: &'static [u32],
        heads: Vec<PlanHead>,
        rows: &'static [u32],
        missing: &'static [u32],
    }

    #[test]
    fn heads_and_plans_are_matched_by_number() {
        let listing = |ids, heads, rows, missing| Listing {
            ids,
            heads,
            rows,
            missing,
        };
        for Listing {
            ids,
            heads,
            rows,
            missing,
        } in [
            listing(&[], Vec::new(), &[], &[]),
            listing(
                &[1, 2, 3],
                vec![head(1, "a", 10), head(2, "b", 30), head(3, "c", 30)],
                &[3, 2, 1],
                &[],
            ),
            listing(&[1, 2], vec![head(1, "a", 10)], &[1], &[2]),
            listing(&[2], vec![head(1, "a", 10), head(2, "b", 20)], &[2], &[]),
            listing(&[1, 2], Vec::new(), &[], &[1, 2]),
        ] {
            let (found, without) = match_heads(ids, heads);
            let listed: Vec<u32> = found.iter().map(|head| head.id).collect();
            assert_eq!(listed, rows, "{ids:?}");
            assert_eq!(without, missing, "{ids:?}");
        }
        let facts = PlanFacts {
            base: "Pebble".to_owned(),
            material: "Aquamarine".to_owned(),
            layouts: 3,
        };
        let known = PlanHead {
            facts: Some(facts.clone()),
            ..head(1, "Aqua", 10)
        };
        assert_eq!(known.summary(), facts.summary());
        assert_eq!(head(1, "Aqua", 10).summary(), "Saved plan");
    }
}
