//! Computes the two version fields of the library protocol.
//!
//! `DesignSummary::version` is a SHA-256 hash over exactly the fields a search row carries, in a
//! fixed order, each length-prefixed so adjacent fields can never collide, and each `Option` tagged
//! present/absent before its value. `DesignSummary::design_version` and `DesignRecord::version` are
//! one revision token ([`revision_token`]) derived from the design's url and the vault's per-entry
//! revision stamp, so a search row can carry it at O(1) cost per row. See the `serve::library`
//! module doc comment.

use pleochroma_net::library::DesignSummary;
use sha2::{Digest, Sha256};

fn hash_str(hasher: &mut Sha256, s: &str) {
    hasher.update((s.len() as u64).to_le_bytes());
    hasher.update(s.as_bytes());
}

fn hash_opt_str(hasher: &mut Sha256, s: Option<&str>) {
    if let Some(s) = s {
        hasher.update([1u8]);
        hash_str(hasher, s);
    } else {
        hasher.update([0u8]);
    }
}

/// SHA-256 over every [`DesignSummary`] field (`concave_tiers` included) except
/// [`DesignSummary::version`], [`DesignSummary::design_version`] and [`DesignSummary::entry_id`].
///
/// `entry_id` is the server database's row number, not part of the design. A mirror keys
/// designs by `url`, so renumbering the database (a rebuilt or re-imported catalogue) must
/// not make every design look changed and force a full re-fetch.
pub(super) fn hash_summary(s: &DesignSummary) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_str(&mut hasher, &s.title);
    hash_str(&mut hasher, &s.url);
    hash_opt_str(&mut hasher, s.design_id.as_deref());
    hash_opt_str(&mut hasher, s.shape.as_deref());
    hash_opt_str(&mut hasher, s.index_gear.as_deref());
    hash_opt_str(&mut hasher, s.facets_count.as_deref());
    hash_opt_str(&mut hasher, s.designer_info.as_deref());
    hash_opt_str(&mut hasher, s.lw_ratio.as_deref());
    hash_opt_str(&mut hasher, s.refractive_index.as_deref());
    hash_opt_str(&mut hasher, s.volume.as_deref());
    hash_opt_str(&mut hasher, s.competition_diagram.as_deref());
    hasher.update([u8::from(s.ignored)]);
    // Appended last: the field order is part of the hash.
    hasher.update(s.concave_tiers.to_le_bytes());
    hasher.finalize().into()
}

/// The revision token of the design at `url`: SHA-256 over a domain tag, the url and its
/// revision stamp (`diagram_entries.updated_at`, which every write that replaces or edits what a
/// design record carries moves strictly upward; `None` for a row that predates the column and
/// was never re-saved) -- O(1) per design, so a whole search page carries it. A version token, not
/// a content hash: it changes exactly when the stamp does, and says nothing about what changed.
///
/// Neither the server's `entry_id` (renumbering a rebuilt catalogue must not look like
/// an edit of every design -- a mirror keys designs by `url`) nor any content goes in.
pub(super) fn revision_token(url: &str, stamp: Option<i64>) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_str(&mut hasher, "pleochroma/design-revision/1");
    hash_str(&mut hasher, url);
    if let Some(t) = stamp {
        hasher.update([1u8]);
        hasher.update(t.to_le_bytes());
    } else {
        hasher.update([0u8]);
    }
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::{hash_summary, revision_token};
    use pleochroma_net::library::DesignSummary;

    fn summary() -> DesignSummary {
        DesignSummary {
            entry_id: 1,
            title: "Scooped Round".to_string(),
            url: "https://example.test/1".to_string(),
            design_id: None,
            shape: Some("Round".to_string()),
            index_gear: Some("96".to_string()),
            facets_count: Some("57+8".to_string()),
            designer_info: None,
            lw_ratio: None,
            refractive_index: None,
            volume: None,
            competition_diagram: None,
            ignored: false,
            version: [0; 32],
            design_version: [0; 32],
            concave_tiers: 0,
        }
    }

    /// The summary hash must move when only a concave field moves, or a mirror would
    /// keep a design that gained a concave tier looking unchanged. It must also ignore
    /// `entry_id` and the two revision fields.
    #[test]
    fn design_summary_version_hash_changes_when_concave_fields_change() {
        let planar = hash_summary(&summary());
        let concave = hash_summary(&DesignSummary {
            concave_tiers: 2,
            ..summary()
        });
        assert_ne!(planar, concave);
        assert_ne!(
            concave,
            hash_summary(&DesignSummary {
                concave_tiers: 3,
                ..summary()
            })
        );
        assert_eq!(
            planar,
            hash_summary(&DesignSummary {
                entry_id: 99,
                design_version: [5; 32],
                ..summary()
            })
        );
    }

    #[test]
    fn the_token_follows_the_url_and_the_stamp_only() {
        let a = revision_token("https://example.test/1", Some(100));
        assert_eq!(a, revision_token("https://example.test/1", Some(100)));
        assert_ne!(a, revision_token("https://example.test/1", Some(101)));
        assert_ne!(a, revision_token("https://example.test/2", Some(100)));
        assert_ne!(
            revision_token("https://example.test/1", None),
            revision_token("https://example.test/1", Some(0))
        );
        assert_ne!(a, [0u8; 32]);
    }
}
