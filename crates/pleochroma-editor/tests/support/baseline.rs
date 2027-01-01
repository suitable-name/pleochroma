//! Exact, counted uses permitted by the editor's host contract. Standard rules
//! have no exceptions. Every new or removed site requires review.

use std::collections::BTreeSet;

use pleochroma_rules::{Allow, Breach, assert_breaches_allowed};

pub(super) const HASH: &str = "process-local hash";
pub(super) const CPU: &str = "CPU query";
pub(super) const WORKER: &str = "worker creation";

#[derive(Clone, Copy)]
pub(super) struct Site {
    pub path: &'static str,
    pub rule: &'static str,
    pub text: &'static str,
    pub count: usize,
    pub reason: &'static str,
}

const WORKERS: &str = "src/sweep/workers.rs";
const SCOPE: &str = "native run_scoped: std::thread::scope(|scope|{";
const THREADS: &str = "The native angle sweep distributes independent solves to scoped threads.";

pub(super) const PERMITTED: &[Site] = &[
    Site {
        path: "src/session/nudge.rs",
        rule: HASH,
        text: "angle_nudge_coalesce_key: std::collections::hash_map::DefaultHasher::new()",
        count: 1,
        reason: "Angle nudges coalesce within one session.",
    },
    Site {
        path: "src/commands/search.rs",
        rule: HASH,
        text: "signature_of: DefaultHasher::new()",
        count: 1,
        reason: "The palette's ranker fingerprints its command set to refold only when it changes.",
    },
    Site {
        path: "src/color_pattern/thumbs.rs",
        rule: HASH,
        text: "swatch_key: DefaultHasher::new()",
        count: 1,
        reason: "The gallery's pictures are kept in the memory of one window, never stored.",
    },
    Site {
        path: "src/color_pattern/thumbs.rs",
        rule: HASH,
        text: "thumbnail_key: DefaultHasher::new()",
        count: 1,
        reason: "The gallery's pictures are kept in the memory of one window, never stored.",
    },
    Site {
        path: "src/explore_view/session.rs",
        rule: HASH,
        text: "ancestry_key: DefaultHasher::new()",
        count: 1,
        reason: "The runs of Design Paths are kept in memory until the design is closed.",
    },
    Site {
        path: WORKERS,
        rule: CPU,
        text: "native default_worker_count: std::thread::available_parallelism()",
        count: 1,
        reason: "The native sweep chooses its default worker count.",
    },
    Site {
        path: WORKERS,
        rule: WORKER,
        text: SCOPE,
        count: 1,
        reason: THREADS,
    },
    Site {
        path: WORKERS,
        rule: WORKER,
        text: "native launch: builder.spawn_scoped(scope,work)",
        count: 1,
        reason: THREADS,
    },
];

/// The rules library consumes one allowance per occurrence. Use one row per
/// distinct site, so copying a row cannot silently raise a limit.
pub(super) fn check(breaches: &[Breach], sites: &[Site]) {
    let mut keys = BTreeSet::new();
    let mut allowed = Vec::new();
    for site in sites {
        let Site {
            path,
            rule,
            text,
            count,
            reason,
        } = *site;
        assert!(
            matches!(rule, HASH | CPU | WORKER),
            "protected rule: {rule}"
        );
        assert!(
            count > 0 && !reason.trim().is_empty(),
            "invalid site: {path}"
        );
        assert!(keys.insert((path, rule, text)), "duplicate site: {path}");
        let found = breaches
            .iter()
            .filter(|hit| hit.path == path && hit.rule == rule && hit.text == text)
            .count();
        assert_eq!(found, count, "{path}: {rule} {text} ({reason})");
        allowed.extend((0..count).map(|_| Allow {
            path,
            rule,
            text,
            reason,
        }));
    }
    assert_breaches_allowed(breaches, &allowed);
}
