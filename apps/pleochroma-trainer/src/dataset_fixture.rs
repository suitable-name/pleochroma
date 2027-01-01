//! The built-in smoke-test data set for the CLI's explicit `--fixture` option and library tests.

use pleochroma_cut_core::Design;

use crate::dataset::{DatasetSplit, DesignEntry};

impl DatasetSplit {
    /// The explicit smoke-test data set: the built-in concave fixture used for all three splits.
    #[must_use]
    pub fn fixture() -> Self {
        Self::from_smoke_fixture(DesignEntry {
            id: -1,
            title: "Concave fixture (smoke test)".to_owned(),
            filename: "concave_fixture".to_owned(),
            design: Design::concave_fixture(),
            authored_material: None,
            physical_size_augmented: false,
        })
    }
}

#[cfg(test)]
mod tests {
    /// True when the attribute and comment block directly above `pub fn fixture` holds an
    /// `allow` attribute.
    fn fixture_block_has_allow(source: &str) -> bool {
        let lines: Vec<&str> = source.lines().collect();
        let Some(at) = lines
            .iter()
            .position(|l| l.trim_start().starts_with("pub fn fixture"))
        else {
            return false;
        };
        lines[..at]
            .iter()
            .rev()
            .take_while(|l| {
                let t = l.trim_start();
                t.starts_with("#[") || t.starts_with("//")
            })
            .any(|l| l.contains("allow("))
    }

    #[test]
    fn smoke_split_preserves_the_explicit_fixture_identity_and_indices() {
        let split = super::DatasetSplit::fixture();
        assert_eq!(split.train, [0]);
        assert_eq!(split.val, [0]);
        assert_eq!(split.test, [0]);
        assert_eq!(split.by_record, [Some(0)]);
        assert_eq!(split.entries[0].id, -1);
        assert_eq!(split.entries[0].filename, "concave_fixture");
        assert!(!split.entries[0].physical_size_augmented);
    }

    /// The smoke fixture has one implementation, with a call site in the CLI and in tests.
    #[test]
    fn fixture_carries_no_dead_code_allow() {
        assert!(!fixture_block_has_allow(include_str!("dataset.rs")));
        assert!(!fixture_block_has_allow(include_str!("dataset_fixture.rs")));
        let old = "    #[must_use]\n    #[allow(dead_code)]\n    pub fn fixture() -> Self {";
        assert!(fixture_block_has_allow(old));
        assert!(
            !include_str!("dataset.rs").contains("pub fn fixture("),
            "the fixture is defined in dataset_fixture.rs only"
        );
    }
}
