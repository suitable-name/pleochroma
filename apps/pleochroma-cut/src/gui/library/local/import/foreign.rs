//! Converts `.gem` (`GemCAD`'s binary save file) and `.gcs` (Gem Cut Studio) designs to `.asc`.
//!
//! Import and the editor's Open... then use the same `.asc` path as every other design.
//!
//! The readers live in `pleochroma_formats::gem` and `gcs`. The conversion is
//! `pleochroma_vault::local::design_file_to_asc_text`, which the record loader and the
//! worker also use. This module only picks the format from a file path.

use pleochroma_formats::native::design::RiRangeChoice;
use pleochroma_vault::local::{DesignFileKind, design_file_to_asc_text};
use std::path::Path;

pub use pleochroma_vault::local::converted_asc_file_name;

/// A faceting-design format other than `.asc` that Import and Open... read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForeignFormat {
    /// `GemCAD`'s binary `.gem` save file.
    Gem,
    /// Gem Cut Studio's XML `.gcs` file.
    Gcs,
}

impl ForeignFormat {
    /// The format `path`'s extension names (case-insensitive), or `None` for any
    /// other extension.
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        match DesignFileKind::from_file_name(&path.file_name()?.to_string_lossy())? {
            DesignFileKind::Gem => Some(Self::Gem),
            DesignFileKind::Gcs => Some(Self::Gcs),
            DesignFileKind::Asc => None,
        }
    }

    /// The format's file extension with its leading dot, for messages.
    #[must_use]
    pub const fn dotted_extension(self) -> &'static str {
        self.kind().dotted_extension()
    }

    /// The matching `pleochroma_vault` design-file kind.
    const fn kind(self) -> DesignFileKind {
        match self {
            Self::Gem => DesignFileKind::Gem,
            Self::Gcs => DesignFileKind::Gcs,
        }
    }
}

/// A `.gem`/`.gcs` design converted to `.asc` cutting instructions.
#[derive(Debug, Clone)]
pub struct ConvertedDesign {
    /// The converted cutting instructions written as `.asc` text.
    pub asc_text: String,
    /// What the reader and converter noted about the source file: a `.gem`
    /// preform section that is not converted, `.gcs` hidden or guide tiers, a
    /// missing refractive index, unknown `.gcs` elements or attributes. Empty for
    /// a clean file.
    pub warnings: Vec<String>,
    /// The frosting a `.gcs` file states, by tier position and facet slot. `.asc` has no
    /// notation for it. The editor applies it with `Design::apply_imported_frosting`, and the
    /// library stores it with the row, since the `.asc` text cannot hold it.
    pub frosting: Vec<(usize, pleochroma_formats::gcs::GcsTierFrosting)>,
    /// The refractive index range a `.gcs` file states; `Off` for a `.gem`.
    pub ri_range: RiRangeChoice,
}

/// Parses `bytes` as a `format` file and converts it to `.asc` cutting
/// instructions (`pleochroma_vault::local::design_file_to_asc_text`).
///
/// # Errors
///
/// A message naming the format and the reader's typed error when the file does
/// not parse, when it describes no facets at all, or when the converted schedule
/// cannot be written as `.asc`.
pub fn convert_foreign_design(
    format: ForeignFormat,
    bytes: &[u8],
) -> Result<ConvertedDesign, String> {
    design_file_to_asc_text(format.dotted_extension(), format.kind(), bytes)
        .map(|file| ConvertedDesign {
            asc_text: file.asc_text,
            warnings: file.warnings,
            frosting: file.frosting,
            ri_range: file.ri_range,
        })
        .map_err(|error| error.to_string())
}

/// A synthetic `.gem` design and a tiny `.gem` encoder, shared by the import tests
/// and the editor's catalogue-record loader tests (the formats crate's own
/// encoder is private to its tests).
#[cfg(test)]
pub mod test_gem {
    /// One tier of [`encode_gem`]'s synthetic design: name, signed `.asc` angle
    /// (crown `+`, pavilion `-`), mast, and index-wheel positions.
    pub type GemTierSpec<'a> = (&'a str, f64, f64, &'a [f64]);

    /// The synthetic four-tier design the `.gem` tests import: pavilion, girdle,
    /// crown and table on a 96 gear, a bounded stone.
    pub const SYNTHETIC_GEM_TIERS: &[GemTierSpec<'static>] = &[
        (
            "P1",
            -41.0,
            0.75,
            &[96.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0],
        ),
        (
            "G1",
            -90.0,
            1.0,
            &[
                96.0, 6.0, 12.0, 18.0, 24.0, 30.0, 36.0, 42.0, 48.0, 54.0, 60.0, 66.0, 72.0, 78.0,
                84.0, 90.0,
            ],
        ),
        (
            "C1",
            35.0,
            0.9,
            &[96.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0],
        ),
        ("T", 0.0, 0.6, &[96.0]),
    ];

    /// Appends one length-prefixed (`u8`) string, as `.gem` stores labels and
    /// headings.
    fn push_gem_string(out: &mut Vec<u8>, text: &str) {
        out.push(u8::try_from(text.len()).expect("test strings are short"));
        out.extend_from_slice(text.as_bytes());
    }

    /// Encodes a synthetic `.gem` file. Each facet holds its normal (`p = n / mast`),
    /// tier, a `name\tinstructions` label (the name on the tier's first facet only), and an
    /// empty vertex list. The file ends with the `-99999.0` sentinel and a trailer that
    /// holds the gear, index and title.
    pub fn encode_gem(tiers: &[GemTierSpec<'_>], gear: i32, title: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for (tier_number, (name, angle, mast, indices)) in (1_i32..).zip(tiers) {
            let theta = angle.abs().to_radians();
            let z_sign = if angle.is_sign_negative() { -1.0 } else { 1.0 };
            for (k, index) in indices.iter().enumerate() {
                let phi = (90.0 - 360.0 * index / f64::from(gear)).to_radians();
                let normal = [
                    theta.sin() * phi.cos(),
                    theta.sin() * phi.sin(),
                    z_sign * theta.cos(),
                ];
                for component in normal {
                    out.extend_from_slice(&(component / mast).to_le_bytes());
                }
                out.extend_from_slice(&tier_number.to_le_bytes());
                let label = if k == 0 {
                    format!("{name}\t")
                } else {
                    "\t".to_string()
                };
                push_gem_string(&mut out, &label);
                out.extend_from_slice(&0_i32.to_le_bytes());
            }
        }
        out.extend_from_slice(&(-99_999.0_f64).to_le_bytes());
        out.extend_from_slice(&8_i32.to_le_bytes());
        out.extend_from_slice(&1_i32.to_le_bytes());
        out.extend_from_slice(&gear.to_le_bytes());
        out.extend_from_slice(&1.54_f64.to_le_bytes());
        out.extend_from_slice(&0x7FFF_u32.to_le_bytes());
        out.extend_from_slice(&0.0_f64.to_le_bytes());
        push_gem_string(&mut out, title);
        for _ in 0..7 {
            push_gem_string(&mut out, "");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ForeignFormat, RiRangeChoice, convert_foreign_design,
        test_gem::{SYNTHETIC_GEM_TIERS, encode_gem},
    };
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};

    #[test]
    fn a_picked_file_brings_the_range_of_its_one_conversion() {
        let schedule = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
        .to_asc_schedule()
        .expect("the design exports");
        let stated = RiRangeChoice::Designer {
            low: 1.7,
            high: Some(2.15),
        };
        let gcs = pleochroma_formats::gcs::to_gcs_string_with_ri_range(&schedule, &[], stated)
            .expect("the schedule writes as .gcs");

        let converted =
            convert_foreign_design(ForeignFormat::Gcs, gcs.as_bytes()).expect("converts");
        let RiRangeChoice::Designer { low, high } = converted.ri_range else {
            panic!("the stated range, got {:?}", converted.ri_range);
        };
        assert!((low - 1.7).abs() < 1e-9, "{low}");
        assert!(
            high.is_some_and(|high| (high - 2.15).abs() < 1e-9),
            "{high:?}"
        );

        let gem = encode_gem(SYNTHETIC_GEM_TIERS, 96, "x");
        let converted = convert_foreign_design(ForeignFormat::Gem, &gem).expect("converts");
        assert_eq!(converted.ri_range, RiRangeChoice::Off);
    }
}
