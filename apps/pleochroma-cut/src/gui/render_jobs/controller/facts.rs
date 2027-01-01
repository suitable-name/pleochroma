//! The row facts cache: where each job computes and whether it is Ray-Traced.
//!
//! The database row holds neither, so the controller reads them from the job's snapshot, once
//! per job revision, with a small serde probe that skips the rest of the text. A new revision
//! or removal drops the entry. Showing the rows
//! (`apply_view`) never decodes a snapshot: it reads this cache only.

use super::super::rows::{FactsMap, JobFacts};
use pleochroma::renderer::engine::EngineSpec;
use pleochroma_render_jobs::ComputeChoice;
use serde::Deserialize;
use std::collections::HashMap;

/// The two keys of a job file that the row needs.
#[derive(Deserialize)]
struct Probe {
    #[serde(default)]
    engine: EngineSpec,
    compute: ProbeCompute,
}

/// `compute`, read for its target only.
#[derive(Deserialize)]
struct ProbeCompute {
    target: ComputeChoice,
}

/// The facts of a job file's text, or `None` when it cannot be read.
pub fn read_facts(snapshot: &str) -> Option<JobFacts> {
    let probe: Probe = serde_json::from_str(snapshot).ok()?;
    Some(JobFacts {
        compute: probe.compute.target,
        is_ray: probe.engine.is_ray(),
    })
}

/// The facts for the last observed revision of each listed job.
#[derive(Debug, Default)]
pub struct FactsCache {
    known: FactsMap,
    /// Also records revisions whose snapshot could not be decoded.
    revisions: HashMap<i64, u32>,
}

impl FactsCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// The revision that was read for each job, so it is not read again.
    pub fn known(&self) -> HashMap<i64, u32> {
        self.revisions.clone()
    }

    /// Drops deleted jobs and superseded revisions, then keeps what was `read` at the listed
    /// revision.
    pub fn take(
        &mut self,
        listed: &HashMap<i64, u32>,
        read: Vec<(i64, u32, Option<JobFacts>)>,
    ) {
        self.revisions
            .retain(|id, revision| listed.get(id) == Some(&*revision));
        self.known.retain(|id, _| self.revisions.contains_key(id));
        for (id, revision, facts) in read {
            if listed.get(&id) == Some(&revision) {
                self.insert(id, revision, facts);
            }
        }
    }

    fn insert(&mut self, id: i64, revision: u32, facts: Option<JobFacts>) {
        self.revisions.insert(id, revision);
        if let Some(facts) = facts {
            self.known.insert(id, facts);
        } else {
            self.known.remove(&id);
        }
    }

    /// Forgets `id`, so the next refresh reads it again.
    pub fn forget(&mut self, id: i64) {
        self.known.remove(&id);
        self.revisions.remove(&id);
    }

    /// The facts the rows are built from.
    pub const fn map(&self) -> &FactsMap {
        &self.known
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ray_text() -> &'static str {
        r#"{"engine":{"engine":"RayTraced"},"format":8,"compute":{"target":"both","transfer":"full_data"},"output":"x.png"}"#
    }

    fn path_text() -> &'static str {
        r#"{"format":8,"compute":{"target":"local","transfer":"full_data"}}"#
    }

    #[test]
    fn the_probe_reads_compute_and_engine_and_nothing_else() {
        assert_eq!(
            read_facts(ray_text()),
            Some(JobFacts {
                compute: ComputeChoice::Both,
                is_ray: true
            })
        );
        assert_eq!(
            read_facts(path_text()),
            Some(JobFacts {
                compute: ComputeChoice::Local,
                is_ray: false
            })
        );
        assert_eq!(read_facts("not json"), None);
        assert_eq!(read_facts(r#"{"format":8}"#), None);
    }

    /// Takes a listing without new facts and gives the rows that are still to be read.
    fn to_read(cache: &mut FactsCache, listed: &HashMap<i64, u32>) -> Vec<(i64, u32)> {
        cache.take(listed, Vec::new());
        let known = cache.known();
        let mut missing: Vec<(i64, u32)> = listed
            .iter()
            .filter(|&(id, _)| !known.contains_key(id))
            .map(|(&id, &revision)| (id, revision))
            .collect();
        missing.sort_unstable();
        missing
    }

    fn sync(cache: &mut FactsCache, reads: &mut Vec<i64>, listed: &[(i64, u32)]) {
        for (id, revision) in to_read(cache, &listed.iter().copied().collect()) {
            reads.push(id);
            cache.insert(id, revision, read_facts(path_text()));
        }
    }

    #[test]
    fn the_cache_reads_once_per_revision_and_follows_local_and_remote_edits() {
        let mut cache = FactsCache::new();
        let mut reads = Vec::new();
        sync(&mut cache, &mut reads, &[(1, 0), (2, 0)]);
        sync(&mut cache, &mut reads, &[(1, 0), (2, 0)]);
        sync(&mut cache, &mut reads, &[(1, 0), (2, 0), (3, 0)]);
        assert_eq!(reads, [1, 2, 3]);

        cache.forget(2);
        sync(&mut cache, &mut reads, &[(1, 0), (2, 0), (3, 0)]);
        assert_eq!(reads, [1, 2, 3, 2]);

        let listed = HashMap::from([(1, 0), (2, 1)]);
        assert_eq!(to_read(&mut cache, &listed), [(2, 1)]);
        assert_eq!(cache.map().len(), 1);
        cache.insert(2, 1, read_facts(ray_text()));
        assert_eq!(to_read(&mut cache, &listed), Vec::new());
        assert_eq!(cache.map()[&2].compute, ComputeChoice::Both);
        assert!(cache.map()[&2].is_ray);

        sync(&mut cache, &mut reads, &[(1, 0), (2, 1), (3, 0)]);
        assert_eq!(reads, [1, 2, 3, 2, 3]);
    }

    #[test]
    fn pruning_a_large_revision_set_only_requests_new_or_changed_rows() {
        let mut cache = FactsCache::new();
        for id in 0..10_000 {
            cache.insert(id, 0, read_facts(path_text()));
        }
        let mut listed: HashMap<_, _> = (5_000..10_000).map(|id| (id, 0)).collect();
        listed.insert(5_001, 1);
        listed.insert(10_001, 0);
        assert_eq!(to_read(&mut cache, &listed), [(5_001, 1), (10_001, 0)]);
        assert_eq!(cache.map().len(), 4_999);
    }

    #[test]
    fn an_unreadable_revision_is_not_asked_again_until_it_changes() {
        let mut cache = FactsCache::new();
        let listed = HashMap::from([(4, 0)]);
        assert_eq!(to_read(&mut cache, &listed), [(4, 0)]);
        cache.insert(4, 0, None);
        assert_eq!(to_read(&mut cache, &listed), Vec::new());
        assert_eq!(cache.map().len(), 0);
        assert_eq!(to_read(&mut cache, &HashMap::from([(4, 1)])), [(4, 1)]);
        cache.insert(4, 1, None);
        cache.forget(4);
        assert_eq!(to_read(&mut cache, &HashMap::from([(4, 1)])), [(4, 1)]);
    }
}
