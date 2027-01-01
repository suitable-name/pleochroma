//! The occupancy walk groups coincident boundary parameters from the group start. The
//! grouping is `partition_point` on a predicate that is relative to the larger magnitude, which
//! is only valid while the predicate is monotone over the sorted events; events that straddle
//! zero (negative, exactly zero, positive, with very different magnitudes) are where a relative
//! tolerance can stop being monotone. A linear group-start scan is the oracle.

use super::{Boundary, coincident, transitions};

/// The transitions with the grouping written as a plain scan from the group start.
fn brute_force(events: &[Boundary]) -> Vec<(u64, u32, bool)> {
    let (mut plane_depth, mut tool_depth) = (0i32, 0i32);
    let mut out = Vec::new();
    let mut at = 0;
    while at < events.len() {
        let first = events[at];
        let mut end = at;
        while end < events.len() && coincident(first.t, events[end].t) {
            end += 1;
        }
        let group = &events[at..end];
        at = end;
        let before = plane_depth > 0 && tool_depth == 0;
        for ev in group {
            match ev.key {
                0 => plane_depth += 1,
                1 => plane_depth -= 1,
                k if k % 2 == 0 => tool_depth += 1,
                _ => tool_depth -= 1,
            }
        }
        let after = plane_depth > 0 && tool_depth == 0;
        if before != after {
            let owner = group
                .iter()
                .filter(|ev| match ev.key {
                    0 => after,
                    1 => !after,
                    k => (k % 2 == 1) == after,
                })
                .min_by_key(|ev| ev.key)
                .expect("one event drives the occupancy transition");
            out.push((owner.t.to_bits(), owner.key, after));
        }
    }
    out
}

fn walked(events: &[Boundary]) -> Vec<(u64, u32, bool)> {
    transitions(events)
        .map(|(ev, after)| (ev.t.to_bits(), ev.key, after))
        .collect()
}

/// xorshift32, as elsewhere in this workspace.
struct Rng(u32);

impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
}

/// Plane-pair and tool-pair intervals whose ends sit at `-1e-12`, `0`, `+1e-9` and at one-ulp
/// neighbours of those (so the relative tolerance bites at very different scales) give the same
/// transitions through the production grouping as through the group-start scan.
#[test]
fn events_straddling_zero_group_like_a_group_start_scan() {
    const ANCHORS: [f64; 6] = [-1.0, -1e-12, 0.0, 1e-9, 1.0, 1e-4];
    let mut rng = Rng(0x1234_5679);
    for case in 0..4_000 {
        let mut events = Vec::new();
        // One plane interval, up to three tool intervals.
        let intervals = 1 + usize::try_from(rng.next() % 4).expect("small");
        for interval in 0..intervals {
            let key = if interval == 0 {
                0
            } else {
                2 * u32::try_from(interval - 1).expect("small") + 2
            };
            let mut ends = [0.0f64; 2];
            for end in &mut ends {
                let anchor = ANCHORS[usize::try_from(rng.next() % 6).expect("small")];
                *end = match rng.next() % 4 {
                    0 => anchor,
                    1 => anchor.mul_add(2.0 * f64::EPSILON, anchor),
                    2 => anchor.mul_add(-4.0 * f64::EPSILON, anchor),
                    _ => anchor + 1e-18,
                };
            }
            let [enter, leave] = if ends[0] <= ends[1] {
                ends
            } else {
                [ends[1], ends[0]]
            };
            events.push(Boundary { t: enter, key });
            events.push(Boundary {
                t: leave,
                key: key + 1,
            });
        }
        events.sort_by(|a, b| a.t.total_cmp(&b.t).then(a.key.cmp(&b.key)));
        assert_eq!(
            walked(&events),
            brute_force(&events),
            "case {case}: {:?}",
            events.iter().map(|e| (e.t, e.key)).collect::<Vec<_>>()
        );
    }
}

/// Three anchors in one fixed set: a plane interval `[-1e-12, 1e-9]` with a
/// tool interval `[0, 1e-9]` inside it. `-1e-12` and `0` are never one group (the tolerance is
/// relative to the larger magnitude), `1e-9` is shared by the plane exit and the tool exit.
#[test]
fn the_fixed_zero_straddling_set_groups_each_anchor_alone_but_the_shared_end() {
    let events = [
        Boundary { t: -1e-12, key: 0 },
        Boundary { t: 0.0, key: 2 },
        Boundary { t: 1e-9, key: 1 },
        Boundary { t: 1e-9, key: 3 },
    ];
    assert!(!coincident(-1e-12, 0.0));
    assert!(!coincident(0.0, 1e-9));
    let got = walked(&events);
    assert_eq!(got, brute_force(&events));
    // Entry at -1e-12 (state true), the tool entry at 0 blocks it (false), and the shared end
    // changes nothing (material was already blocked, then the plane exit closes the stone).
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0], ((-1e-12f64).to_bits(), 0, true));
    assert_eq!(got[1].1, 2);
    assert!(!got[1].2);
}
