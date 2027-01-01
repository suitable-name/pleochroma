//! Which file a design's done marks live in.
//!
//! A design that carries an id (a `.psdd` file saved once has a UUID in its `[meta]`
//! table) keeps its marks under that id, so they survive edits and renames. A design
//! without one is keyed by the SHA-256 of its native text without metadata: the marks then
//! belong to exactly this design and are gone after any edit (an undo brings them back).
//! A design that gets its id on the first save adopts the marks it had under its text hash.
//!
//! Both keys name a file, so removing a design's marks means removing both files:
//! [`ProgressKeys::into_stems`] lists them.

use pleochroma_cut_core::{
    Design,
    native::{CompatColorMemo, DesignExtras, design_to_file_remembering},
};
use pleochroma_formats::native::design as design_file;

use crate::app_state::AppState;

/// A failed text hash. Every unwritable design shares this value, so it cannot identify
/// a design's progress file.
pub(super) const UNREADABLE_KEY: &str = "sha-unreadable";

/// The two keys of a design's marks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProgressKeys {
    /// The key the marks are stored under now.
    pub primary: String,
    /// The key the marks had before the design got an id, when `primary` is an id key.
    pub legacy: Option<String>,
}

impl ProgressKeys {
    /// Every key a file of this design can carry, the current one first. The shared
    /// fallback key of an unwritable design is left out.
    pub(super) fn into_stems(self) -> Vec<String> {
        let mut stems = vec![self.primary];
        stems.extend(self.legacy);
        stems.retain(|stem| stem != UNREADABLE_KEY);
        stems
    }
}

/// The keys of `state`'s design. See the module docs.
pub(super) fn progress_keys(state: &AppState) -> ProgressKeys {
    keys_of(
        &state.document.metadata.id,
        &crate::document::native_named_design(state),
        &state.document.compat_color,
    )
}

/// The keys of `design`, whose `[meta]` id is `id` (empty when it has none). The text is
/// written with `compat_color`, the memo of whoever holds the design.
pub(super) fn keys_of(id: &str, design: &Design, compat_color: &CompatColorMemo) -> ProgressKeys {
    let id = sanitize(id);
    if id.is_empty() {
        ProgressKeys {
            primary: text_key(design, compat_color),
            legacy: None,
        }
    } else {
        ProgressKeys {
            primary: format!("id-{id}"),
            legacy: legacy_key(text_key(design, compat_color)),
        }
    }
}

/// `text_key` as the legacy key of a design with an id, unless it is the shared fallback
/// of an unwritable design: that file belongs to no design in particular, so binding to it
/// would adopt the marks of another design and a reset would delete them.
fn legacy_key(text_key: String) -> Option<String> {
    (text_key != UNREADABLE_KEY).then_some(text_key)
}

/// The key from the design's native text without metadata.
fn text_key(design: &Design, compat_color: &CompatColorMemo) -> String {
    let extras = DesignExtras::default();
    let file = design_to_file_remembering(design, None, &extras, compat_color);
    match design_file::to_string(&file) {
        Ok(text) => format!("sha-{}", sha256_hex(text.as_bytes())),
        Err(error) => {
            tracing::warn!(%error, "the design's text could not be hashed for its done marks");
            UNREADABLE_KEY.to_owned()
        }
    }
}

/// `id` reduced to the characters of a UUID, so it is safe as a file name.
fn sanitize(id: &str) -> String {
    id.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}

/// SHA-256 of `data` as 64 lowercase hexadecimal digits.
pub(super) fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;

    Sha256::digest(data)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
    };
    use pleochroma_cut_core::{material::VariantChoice, templates::TEMPLATES};
    use pleochroma_editor::EditorSession;

    /// Fails when a key solves the variant's compatibility color again for
    /// the same holder, or when sharing the memo changes a key.
    #[test]
    fn two_keys_of_one_design_solve_the_compatibility_color_once() {
        let template = &TEMPLATES[0];
        let spec = template.fresh_spec(template.default_material_selection());
        let mut design = EditorSession::from_template(spec, 1).design;
        design.material.name = Some("Sapphire".to_owned());
        design.material = design.material.with_color_variant(Some(VariantChoice {
            key: "user.keys".to_owned(),
            label: "Key Test".to_owned(),
            absorption: AbsorptionTensor::uniaxial(
                vec![AbsorptionBand::new(580.0, 40.0, 0.4)],
                vec![AbsorptionBand::new(450.0, 30.0, 0.1)],
            ),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: 5.5,
        }));
        let shared = CompatColorMemo::default();

        let first = keys_of("", &design, &shared);
        assert_eq!(keys_of("", &design, &shared), first);
        assert_eq!(shared.solves(), 1);
        assert_eq!(keys_of("", &design, &CompatColorMemo::default()), first);
    }

    #[test]
    fn sha256_matches_the_published_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // Two blocks of input (the padding spills into a second block).
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn sanitize_keeps_only_uuid_characters() {
        assert_eq!(sanitize(" 8f2c-AA01/../x "), "8f2c-AA01x");
        assert_eq!(sanitize(""), "");
    }

    #[test]
    fn the_shared_fallback_is_never_the_legacy_key_of_a_design_with_an_id() {
        assert_eq!(legacy_key(UNREADABLE_KEY.to_owned()), None);
        assert_eq!(legacy_key("sha-123".to_owned()), Some("sha-123".to_owned()));
    }

    #[test]
    fn stems_list_the_current_key_first_and_skip_the_shared_fallback() {
        let both = ProgressKeys {
            primary: "id-abc".to_owned(),
            legacy: Some("sha-123".to_owned()),
        };
        assert_eq!(both.into_stems(), ["id-abc", "sha-123"]);
        let only_text = ProgressKeys {
            primary: "sha-123".to_owned(),
            legacy: None,
        };
        assert_eq!(only_text.into_stems(), ["sha-123"]);
        let unreadable = ProgressKeys {
            primary: "id-abc".to_owned(),
            legacy: Some(UNREADABLE_KEY.to_owned()),
        };
        assert_eq!(unreadable.into_stems(), ["id-abc"]);
        let nothing_else = ProgressKeys {
            primary: UNREADABLE_KEY.to_owned(),
            legacy: None,
        };
        assert_eq!(nothing_else.into_stems(), [] as [String; 0]);
    }
}
