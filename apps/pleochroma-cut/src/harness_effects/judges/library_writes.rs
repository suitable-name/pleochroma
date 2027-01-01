//! What a library file holds about its designs, and which designs a call has written to.

use std::collections::{BTreeMap, BTreeSet};

/// The flags of every design in a library file, and the designs left out of plans.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoredFlags {
    /// The id of each design to its `ignored` flag and its `updated_at`.
    pub rows: BTreeMap<i64, (bool, i64)>,
    /// The ids of the designs left out of plans.
    pub excluded: BTreeSet<i64>,
}

/// The ids whose row or planner mark differs, came or went, apart from `toggled`, in order.
#[must_use]
pub fn changed_elsewhere(before: &StoredFlags, after: &StoredFlags, toggled: i64) -> Vec<i64> {
    let ids: BTreeSet<i64> = before
        .rows
        .keys()
        .chain(after.rows.keys())
        .chain(&before.excluded)
        .chain(&after.excluded)
        .copied()
        .collect();
    ids.into_iter()
        .filter(|id| {
            *id != toggled
                && (before.rows.get(id) != after.rows.get(id)
                    || before.excluded.contains(id) != after.excluded.contains(id))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{StoredFlags, changed_elsewhere};

    /// One change made to the library and the designs it must name.
    struct Case {
        change: fn(&mut StoredFlags),
        expected: &'static [i64],
    }

    #[test]
    fn a_write_to_another_design_is_named() {
        let before = StoredFlags {
            rows: [(1, (false, 10)), (2, (false, 10)), (3, (true, 10))].into(),
            excluded: [3].into(),
        };
        let cases = [
            Case {
                change: |_| {},
                expected: &[],
            },
            Case {
                change: |flags| {
                    flags.rows.insert(2, (true, 11));
                },
                expected: &[],
            },
            Case {
                change: |flags| {
                    flags.rows.insert(2, (true, 11));
                    flags.rows.insert(1, (true, 11));
                },
                expected: &[1],
            },
            Case {
                change: |flags| {
                    flags.rows.insert(1, (false, 11));
                },
                expected: &[1],
            },
            Case {
                change: |flags| flags.excluded = [2, 3].into(),
                expected: &[],
            },
            Case {
                change: |flags| flags.excluded = [1, 3].into(),
                expected: &[1],
            },
            Case {
                change: |flags| flags.excluded.clear(),
                expected: &[3],
            },
            Case {
                change: |flags| {
                    flags.rows.insert(9, (false, 10));
                },
                expected: &[9],
            },
            Case {
                change: |flags| {
                    flags.rows.remove(&1);
                },
                expected: &[1],
            },
            Case {
                change: |flags| {
                    flags.rows.insert(3, (false, 10));
                    flags.rows.insert(1, (true, 10));
                },
                expected: &[1, 3],
            },
        ];
        for (number, case) in cases.iter().enumerate() {
            let mut after = before.clone();
            (case.change)(&mut after);
            assert_eq!(
                changed_elsewhere(&before, &after, 2),
                case.expected,
                "case {number}"
            );
        }
    }
}
