//! What a write of the custom-material library may replace, what a save writes, and how the
//! page's lists follow the store.
//!
//! The browser's library is shared by every tab of the origin, so a write states what it
//! expects under its key and is checked against what is there in the same transaction
//! ([`check_expected`]). The page's catalogue and record list then take exactly the record
//! that was committed ([`register_stored`]).

use pleochroma::optics::materials::GemMaterial;
use pleochroma_editor::material_editor::{LibraryMaterialRecord, kept_side, save_failed_text};

use super::{STORED_CUSTOM_MATERIAL_VERSION, StoredCustomMaterial, catalogue_of};

/// Why a write of the library did not happen.
#[derive(Debug, Clone, PartialEq)]
pub enum WriteRefusal {
    /// The store holds something else under the name than the writer expected.
    Changed {
        /// The material's name.
        name: String,
        /// What the store holds, `None` when the record is gone.
        current: Option<Box<StoredCustomMaterial>>,
    },
    /// The record under the name cannot be read by this version and is left as it is.
    Unreadable {
        /// The material's name.
        name: String,
        /// Why it cannot be read.
        reason: String,
    },
    /// The database failed.
    Failed(String),
}

impl WriteRefusal {
    /// What the Material Editor says when its Save of the material `name` met this refusal.
    ///
    /// A database failure takes the shared save sentence (`save_failed_text`).
    /// [`Self::Changed`] and [`Self::Unreadable`] take none, on purpose: each is already a
    /// whole sentence that names the material and says that nothing was written.
    #[must_use]
    pub fn save_sentence(&self, name: &str) -> String {
        match self {
            Self::Failed(reason) => save_failed_text(name, reason),
            Self::Changed { .. } | Self::Unreadable { .. } => self.to_string(),
        }
    }
}

impl std::fmt::Display for WriteRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Changed { name, current } => {
                write!(
                    f,
                    "The material '{name}' changed in this browser since it was loaded, for \
                     example in another tab. Nothing was written."
                )?;
                if current.is_some() {
                    f.write_str(" Do it again to act on the stored version.")?;
                }
                Ok(())
            }
            Self::Unreadable { name, reason } => write!(
                f,
                "A material stored as '{name}' cannot be read by this version, so nothing was \
                 written and it was left as it is. {reason}"
            ),
            Self::Failed(text) => f.write_str(text),
        }
    }
}

impl From<String> for WriteRefusal {
    fn from(text: String) -> Self {
        Self::Failed(text)
    }
}

/// Whether a write that expects `expected` under `name` (`None`: nothing) may go ahead over
/// `found`, the record read in the same transaction (`None`: nothing is stored, `Err`: it
/// cannot be read).
///
/// # Errors
///
/// [`WriteRefusal::Unreadable`] for a record that cannot be read, [`WriteRefusal::Changed`]
/// when the store does not hold what was expected.
pub fn check_expected(
    name: &str,
    found: Option<Result<StoredCustomMaterial, String>>,
    expected: Option<&StoredCustomMaterial>,
) -> Result<(), WriteRefusal> {
    let current = match found {
        None => None,
        Some(Ok(stored)) => Some(stored),
        Some(Err(reason)) => {
            return Err(WriteRefusal::Unreadable {
                name: name.to_owned(),
                reason,
            });
        }
    };
    if current.as_ref() == expected {
        Ok(())
    } else {
        Err(WriteRefusal::Changed {
            name: name.to_owned(),
            current: current.map(Box::new),
        })
    }
}

/// Whether `stored` holds color data a save must not drop.
#[must_use]
pub const fn has_zones(stored: &StoredCustomMaterial) -> bool {
    stored.pattern_json.is_some() || stored.zoning_json.is_some()
}

/// The stored material whose Color Pattern and zones a save keeps ([`kept_side`]): the replaced
/// material's own, else those of the material the dialog was filled from.
#[must_use]
pub fn kept_material<'a>(
    existing: Option<&'a StoredCustomMaterial>,
    origin: Option<&'a StoredCustomMaterial>,
) -> Option<&'a StoredCustomMaterial> {
    let origin = origin.filter(|origin| {
        existing.is_none_or(|own| !own.record.name.eq_ignore_ascii_case(&origin.record.name))
    });
    kept_side(existing, origin, has_zones)
}

/// The stored record a Material Editor save of `record` writes.
///
/// It keeps the Color Pattern and color zones of `kept`: the stored material being replaced,
/// else the material the dialog was filled from. `zoning_relative` overrides the
/// relative-to-stone setting of kept zones (the Material Editor's checkbox); `None` keeps it.
/// `updated_ms` is zero for the write to stamp.
#[must_use]
pub fn stored_for_save(
    record: LibraryMaterialRecord,
    kept: Option<&StoredCustomMaterial>,
    zoning_relative: Option<bool>,
) -> StoredCustomMaterial {
    StoredCustomMaterial {
        version: STORED_CUSTOM_MATERIAL_VERSION,
        record,
        pattern_json: kept.and_then(|kept| kept.pattern_json.clone()),
        zoning_json: kept.and_then(|kept| kept.zoning_json.clone()),
        zoning_relative: kept.is_some_and(|kept| {
            if kept.zoning_json.is_some() {
                zoning_relative.unwrap_or(kept.zoning_relative)
            } else {
                kept.zoning_relative
            }
        }),
        updated_ms: 0.0,
    }
}

/// Makes the page's lists hold `current` as the material called `name`.
///
/// For `None` they hold nothing of that name. Names are compared ignoring ASCII case; other
/// materials of `catalogue` (those a design file brought) stay. Returns the sentences of what
/// could not be built.
pub fn register_stored(
    catalogue: &mut Vec<GemMaterial>,
    records: &mut Vec<StoredCustomMaterial>,
    name: &str,
    current: Option<&StoredCustomMaterial>,
) -> Vec<String> {
    let same = |other: &str| other.eq_ignore_ascii_case(name);
    let Some(current) = current else {
        records.retain(|stored| !same(&stored.record.name));
        catalogue.retain(|material| !same(&material.name));
        return Vec::new();
    };
    match records.iter_mut().find(|stored| same(&stored.record.name)) {
        Some(entry) => entry.clone_from(current),
        None => records.push(current.clone()),
    }
    let (materials, problems) = catalogue_of(std::slice::from_ref(current));
    match materials.into_iter().next() {
        Some(built) => match catalogue.iter_mut().find(|material| same(&material.name)) {
            Some(entry) => *entry = built,
            None => catalogue.push(built),
        },
        None => catalogue.retain(|material| !same(&material.name)),
    }
    problems
}

/// Adds the library `loaded` at start-up to the page's lists, leaving every name the page
/// already holds a record of as it is: that one was saved while the library was still loading.
pub fn adopt_loaded(
    catalogue: &mut Vec<GemMaterial>,
    records: &mut Vec<StoredCustomMaterial>,
    loaded: Vec<StoredCustomMaterial>,
) -> Vec<String> {
    let mut problems = Vec::new();
    for stored in loaded {
        let name = stored.record.name.clone();
        if records
            .iter()
            .any(|held| held.record.name.eq_ignore_ascii_case(&name))
        {
            continue;
        }
        problems.extend(register_stored(catalogue, records, &name, Some(&stored)));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stored(name: &str, refractive_index: f32) -> StoredCustomMaterial {
        stored_for_save(
            LibraryMaterialRecord {
                name: name.to_owned(),
                refractive_index,
                dispersion: 0.014,
                ..LibraryMaterialRecord::default()
            },
            None,
            None,
        )
    }

    #[test]
    fn a_replaced_record_keeps_its_zones_and_a_new_one_takes_the_origins() {
        let mut own = stored("Y", 1.7);
        own.zoning_json = Some("zones".to_owned());
        let plain = stored("Y", 1.7);
        let mut origin = stored("X", 1.7);
        origin.pattern_json = Some("pattern".to_owned());
        let mut same = stored("Y", 1.7);
        same.pattern_json = Some("pattern".to_owned());
        assert_eq!(kept_material(None, Some(&same)), Some(&same));
        assert_eq!(kept_material(Some(&own), Some(&origin)), Some(&own));
        assert_eq!(kept_material(Some(&plain), Some(&origin)), Some(&origin));
        assert_eq!(kept_material(Some(&plain), Some(&same)), Some(&plain));
        assert_eq!(kept_material(None, None), None);
    }

    /// A write goes ahead only over exactly what it expects. Fails
    /// when a changed, appeared or unreadable record is overwritten.
    #[test]
    fn a_write_replaces_only_what_it_expects() {
        let mine = stored("My Garnet", 1.76);
        let theirs = stored("my garnet", 1.81);
        assert_eq!(check_expected("My Garnet", None, None), Ok(()));
        assert_eq!(
            check_expected("My Garnet", Some(Ok(mine.clone())), Some(&mine)),
            Ok(())
        );
        for (found, expected) in [
            (Some(Ok(theirs.clone())), Some(&mine)),
            (Some(Ok(theirs)), None),
            (None, Some(&mine)),
        ] {
            assert!(
                matches!(
                    check_expected("My Garnet", found, expected),
                    Err(WriteRefusal::Changed { .. })
                ),
                "{expected:?}"
            );
        }
        assert_eq!(
            check_expected("My Garnet", Some(Err("newer".to_owned())), None),
            Err(WriteRefusal::Unreadable {
                name: "My Garnet".to_owned(),
                reason: "newer".to_owned(),
            })
        );
    }

    /// A failed database write reads as both dialogs' save
    /// sentence; a changed row keeps its own, which already names the material. Fails when
    /// the reason is shown bare or the name is said twice.
    #[test]
    fn a_refused_save_reads_as_one_sentence() {
        assert_eq!(
            WriteRefusal::Failed("disk full".to_owned()).save_sentence("My Garnet"),
            "Could not save 'My Garnet': disk full"
        );
        let changed = WriteRefusal::Changed {
            name: "My Garnet".to_owned(),
            current: None,
        };
        assert_eq!(
            changed.save_sentence("My Garnet"),
            "The material 'My Garnet' changed in this browser since it was loaded, for \
             example in another tab. Nothing was written."
        );
    }

    /// A library that arrives late does not undo a material saved
    /// while it was loading, and adds the others.
    #[test]
    fn a_late_library_keeps_what_was_saved_meanwhile() {
        let mut catalogue = Vec::new();
        let mut records = Vec::new();
        let saved = stored("My Garnet", 1.81);
        assert_eq!(
            register_stored(&mut catalogue, &mut records, "My Garnet", Some(&saved)),
            [] as [String; 0]
        );
        let loaded = vec![stored("my garnet", 1.76), stored("Other", 1.6)];
        assert_eq!(
            adopt_loaded(&mut catalogue, &mut records, loaded),
            [] as [String; 0]
        );
        let names: Vec<(&str, f32)> = records
            .iter()
            .map(|held| (held.record.name.as_str(), held.record.refractive_index))
            .collect();
        assert_eq!(names, [("My Garnet", 1.81), ("Other", 1.6)]);
        assert_eq!(catalogue.len(), 2);
        let _ = register_stored(&mut catalogue, &mut records, "OTHER", None);
        assert_eq!((records.len(), catalogue.len()), (1, 1));
    }
}
