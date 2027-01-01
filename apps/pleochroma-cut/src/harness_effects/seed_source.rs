//! Whose designs a library seed of the harness stores.

/// Whose designs a seed stores: the cutter's own imports, or designs of the wider catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeedSource {
    /// Imports of the cutter, under their own `local://` address.
    Own,
    /// Designs as a mirrored library has them, under a web address and the catalog source.
    Catalog,
}

impl SeedSource {
    /// The address that replaces the import's own `local://` address; `None` keeps it.
    #[must_use]
    pub fn address(self, file_name: &str) -> Option<String> {
        match self {
            Self::Own => None,
            Self::Catalog => Some(format!("https://catalog.invalid/{file_name}")),
        }
    }

    /// The vault source the design is saved under.
    #[must_use]
    pub const fn source_id(self) -> &'static str {
        match self {
            Self::Own => pleochroma_vault::local::LOCAL_SOURCE_ID,
            Self::Catalog => pleochroma_vault::db::sqlite::LEGACY_SOURCE_ID,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::SeedSource;
    use pleochroma_vault::{
        db::sqlite::LEGACY_SOURCE_ID,
        local::{LOCAL_SOURCE_ID, is_local_url},
    };

    #[test]
    fn a_catalog_seed_is_no_design_of_the_cutter() {
        assert_eq!(SeedSource::Own.address("a.asc"), None);
        let catalog = SeedSource::Catalog.address("a.asc");
        assert_eq!(catalog.as_deref(), Some("https://catalog.invalid/a.asc"));
        assert_eq!(SeedSource::Own.source_id(), LOCAL_SOURCE_ID);
        assert_eq!(SeedSource::Catalog.source_id(), LEGACY_SOURCE_ID);
        assert_ne!(SeedSource::Own.source_id(), SeedSource::Catalog.source_id());
        assert!(!catalog.is_some_and(|address| is_local_url(&address)));
        assert!(is_local_url("local://a.asc"));
    }
}
