//! The inclusion and play-of-color choice a design file states, as the library stores it.
//!
//! It is the canonical text of the two `[render_effects]` tables (`diagram_inclusion_effects`),
//! which the cached-render fingerprints hash. A file that states neither reads as `None`.
//!
//! # The canonical text
//!
//! `v1|{inclusions}|{structure}`; a table the file does not state is `-`.
//!
//! - inclusions: `i:` and the fields joined by `,`: preset (text), density (float), turn
//!   (optional float), sheen (optional text), color (optional text).
//! - structure: `s:` and the fields joined by `,`: pattern (text), seed (decimal), size
//!   (optional float), color low (float), color high (float), purity (float), coverage (float).
//! - text is `{byte length}:{text}`; a float is the 16 hex digits of its IEEE bits; an absent
//!   optional is `-`.
//!
//! Keys of a table that this build does not claim (`unknown`) are not part of the text, so a
//! file from a newer build reads like the same choice without them. A field added later is
//! appended at the end of its table's list, is encoded only when it differs from its default
//! (so the text of every older choice stays the same), and no field is ever reordered; a
//! change in the meaning of an existing field bumps [`INCLUSION_EFFECTS_TEXT_VERSION`].

use super::native_design::parse_document;
use pleochroma_formats::native::design::{
    DesignFile, InclusionEffectsTable, StructureEffectsTable,
};

/// The version at the start of every stored inclusion-effects text. A stored text that does not
/// start with it (`v1|`) is an older form and is rewritten from the design file on open.
pub const INCLUSION_EFFECTS_TEXT_VERSION: &str = "v1";

/// `text` as `{byte length}:{text}`, so no value can run into its neighbour.
fn text(value: &str) -> String {
    format!("{}:{value}", value.len())
}

/// `value` as the 16 hex digits of its IEEE bits.
fn float(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

/// `encode(value)`, or `-` for an absent value.
fn optional<T>(value: Option<T>, encode: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| "-".to_owned(), encode)
}

fn inclusions_text(table: &InclusionEffectsTable) -> String {
    format!(
        "i:{},{},{},{},{}",
        text(&table.preset),
        float(table.density),
        optional(table.turn_deg, float),
        optional(table.sheen.as_deref(), text),
        optional(table.color.as_deref(), text),
    )
}

fn structure_text(table: &StructureEffectsTable) -> String {
    format!(
        "s:{},{},{},{},{},{},{}",
        text(&table.pattern),
        table.seed,
        optional(table.size, float),
        float(table.color_low_nm),
        float(table.color_high_nm),
        float(table.purity),
        float(table.coverage),
    )
}

/// The canonical text (see the module doc) of the `[render_effects.inclusions]` and
/// `[render_effects.structure]` tables `file` states; `None` when it states neither.
///
/// The text is kept only to be compared with the text of another parse (the cached-render
/// fingerprints hash it); it is never parsed.
#[must_use]
pub fn inclusion_effects_of(file: &DesignFile) -> Option<String> {
    let effects = file.render_effects.as_ref()?;
    if effects.inclusions.is_none() && effects.structure.is_none() {
        return None;
    }
    Some(format!(
        "{INCLUSION_EFFECTS_TEXT_VERSION}|{}|{}",
        optional(effects.inclusions.as_ref(), inclusions_text),
        optional(effects.structure.as_ref(), structure_text),
    ))
}

/// [`inclusion_effects_of`] for a stored design file's bytes.
///
/// The bytes are a `.psdd` file; `None` for bytes that are not a readable design file.
/// Used to backfill the table for existing rows and to follow a mirrored design's attached
/// file.
#[must_use]
pub fn inclusion_effects_of_bytes(bytes: &[u8]) -> Option<String> {
    inclusion_effects_of(&parse_document(bytes)?)
}

#[cfg(test)]
mod tests {
    use super::{
        super::native_design::tests::{design_file_of, sample_tier},
        *,
    };
    use pleochroma_formats::native::design::RenderEffectsTable;

    fn inclusions() -> InclusionEffectsTable {
        InclusionEffectsTable {
            preset: "Fine Silk".to_owned(),
            density: 0.5,
            turn_deg: Some(90.0),
            sheen: Some("Soft".to_owned()),
            color: Some("Blue".to_owned()),
            unknown: toml::Table::new(),
        }
    }

    fn structure() -> StructureEffectsTable {
        StructureEffectsTable {
            pattern: "Pinfire".to_owned(),
            seed: 12_345,
            size: Some(2.0),
            color_low_nm: 440.0,
            color_high_nm: 680.0,
            purity: 0.05,
            coverage: 0.8,
            unknown: toml::Table::new(),
        }
    }

    fn file_with(
        inclusions: Option<InclusionEffectsTable>,
        structure: Option<StructureEffectsTable>,
    ) -> DesignFile {
        design_file_of(vec![sample_tier("C1", 35.0)]).with_render_effects(RenderEffectsTable {
            inclusions,
            structure,
            ..RenderEffectsTable::default()
        })
    }

    fn text_of(
        inclusions: Option<InclusionEffectsTable>,
        structure: Option<StructureEffectsTable>,
    ) -> Option<String> {
        inclusion_effects_of(&file_with(inclusions, structure))
    }

    /// The stored text is the versioned canonical form, written here by hand from the
    /// module's spec (the float bits are those of 0.5, 90, 2, 440, 680, 0.05 and 0.8).
    #[test]
    fn the_inclusion_effects_text_is_the_pinned_canonical_form() {
        assert_eq!(
            text_of(Some(inclusions()), Some(structure())).as_deref(),
            Some(
                "v1|i:9:Fine Silk,3fe0000000000000,4056800000000000,4:Soft,4:Blue\
                 |s:7:Pinfire,12345,4000000000000000,407b800000000000,4085400000000000,\
                 3fa999999999999a,3fe999999999999a"
            )
        );
        let mut plain = inclusions();
        plain.turn_deg = None;
        plain.sheen = None;
        plain.color = None;
        assert_eq!(
            text_of(Some(plain), None).as_deref(),
            Some("v1|i:9:Fine Silk,3fe0000000000000,-,-,-|-")
        );
        let mut bare = structure();
        bare.size = None;
        assert_eq!(
            text_of(None, Some(bare)).as_deref(),
            Some(
                "v1|-|s:7:Pinfire,12345,-,407b800000000000,4085400000000000,\
                 3fa999999999999a,3fe999999999999a"
            )
        );
        assert_eq!(text_of(None, None), None);
    }

    /// Keys a newer build wrote (`unknown`) are not part of the text.
    #[test]
    fn keys_this_build_does_not_claim_do_not_change_the_text() {
        let known = text_of(Some(inclusions()), Some(structure()));
        let mut with_extra = inclusions();
        with_extra
            .unknown
            .insert("future_key".to_owned(), toml::Value::from("x"));
        let mut structure_extra = structure();
        structure_extra
            .unknown
            .insert("another".to_owned(), toml::Value::from(7));
        assert_eq!(text_of(Some(with_extra), Some(structure_extra)), known);
    }

    /// The text differs exactly when a stated value differs, also where a joined form
    /// would have run two fields together.
    #[test]
    fn texts_differ_exactly_when_a_stated_value_differs() {
        let base = text_of(Some(inclusions()), Some(structure()));
        assert_eq!(text_of(Some(inclusions()), Some(structure())), base);

        let mut variants: Vec<Option<String>> = Vec::new();
        let mut each_inclusion = |change: &dyn Fn(&mut InclusionEffectsTable)| {
            let mut table = inclusions();
            change(&mut table);
            variants.push(text_of(Some(table), Some(structure())));
        };
        each_inclusion(&|t| t.preset = "Fine Silk2".to_owned());
        each_inclusion(&|t| t.density = 0.500_000_1);
        each_inclusion(&|t| t.turn_deg = None);
        each_inclusion(&|t| t.turn_deg = Some(90.5));
        each_inclusion(&|t| t.sheen = None);
        each_inclusion(&|t| t.sheen = Some("Sharp".to_owned()));
        each_inclusion(&|t| t.color = None);
        each_inclusion(&|t| t.color = Some("Grey".to_owned()));
        let mut each_structure = |change: &dyn Fn(&mut StructureEffectsTable)| {
            let mut table = structure();
            change(&mut table);
            variants.push(text_of(Some(inclusions()), Some(table)));
        };
        each_structure(&|t| t.pattern = "Harlequin".to_owned());
        each_structure(&|t| t.seed = 12_346);
        each_structure(&|t| t.size = None);
        each_structure(&|t| t.size = Some(2.5));
        each_structure(&|t| t.color_low_nm = 441.0);
        each_structure(&|t| t.color_high_nm = 681.0);
        each_structure(&|t| t.purity = 0.06);
        each_structure(&|t| t.coverage = 0.9);
        variants.push(text_of(None, Some(structure())));
        variants.push(text_of(Some(inclusions()), None));

        for (i, variant) in variants.iter().enumerate() {
            assert_ne!(variant, &base, "variant {i} reads like the base");
            for (j, other) in variants.iter().enumerate().take(i) {
                assert_ne!(variant, other, "variants {i} and {j} read alike");
            }
        }

        // Preset "a,b" with no sheen against preset "a" with sheen "b": a bare comma join
        // would read both as `a,b`.
        let mut comma = inclusions();
        comma.preset = "a,b".to_owned();
        comma.sheen = None;
        let mut split = inclusions();
        split.preset = "a".to_owned();
        split.sheen = Some("b".to_owned());
        assert_ne!(
            text_of(Some(comma), None),
            text_of(Some(split), None),
            "a comma inside a text does not move a field"
        );
    }
}
