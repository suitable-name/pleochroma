//! Reading, writing and recognising self-contained design files.
//!
//! The reader is header-first: `format` and `version` are read and judged before the
//! rest of the file is parsed, so a file of another kind or from a newer major
//! version gets its own typed error even when the rest of it would not parse.

use super::{
    attachment::{
        AttachmentBlob, AttachmentsError, attachment_blobs, check_attachments_encoded,
        validate_attachments,
    },
    names::NameRules,
    numbers::{check_numbers, check_writable_numbers},
    schema::{
        CONCAVE_FRAME_V0, CONCAVE_FRAME_V1, DESIGN_FORMAT, DESIGN_VERSION_TARGET_KINDS, DesignFile,
        MAX_DESIGN_TIERS, is_design_format,
    },
};
use crate::asc::AscParseError;
use std::{collections::BTreeSet, fmt};

/// Why a design file could not be written or read.
#[derive(Debug)]
#[non_exhaustive]
pub enum DesignFileError {
    /// The document could not be serialised (in practice unreachable for the named
    /// fields; surfaced because the `unknown` tables can hold arbitrary values).
    Serialize(toml::ser::Error),
    /// The text is not valid TOML, or does not match the schema.
    Parse(toml::de::Error),
    /// The file is not a design file: its `format` key is missing or names another
    /// format. `found` is the format it named, if any.
    NotADesignFile {
        /// The `format` value the file carries, when it has one.
        found: Option<String>,
    },
    /// The header has no `version` key.
    MissingVersion,
    /// The `version` key is below 1 or does not fit a version number.
    InvalidVersion(i64),
    /// The file was written by a newer major version than this build reads.
    UnsupportedVersion {
        /// The version the file declares.
        found: i64,
        /// The newest version this build reads.
        supported: u32,
    },
    /// A tier has no `angle_deg` or no `indices`.
    TierMissingGeometry {
        /// Zero-based position of the tier in the file.
        index: usize,
    },
    /// A concave tier has no tool code or no finite diameter. Refused rather than
    /// defaulted: a guessed tool would cut a different stone than the one saved.
    ConcaveTierMissingGeometry {
        /// Zero-based position of the concave tier in the file.
        index: usize,
    },
    /// The file carries concave tiers in a frame convention this build does not know
    /// (or none at all), so their X, Y, Z and θ cannot be interpreted.
    UnsupportedConcaveFrame {
        /// The `concave_frame` value the file carries (empty when it has none).
        frame: String,
    },
    /// Two tiers carry the same `tier_id`.
    DuplicateTierId(u64),
    /// A field holds a value outside what a design can be.
    InvalidField {
        /// The key (or table) at fault.
        field: &'static str,
        /// What is wrong with it.
        reason: String,
    },
    /// The `[[attachments]]` array is refused: a bad or duplicate name, a size over the
    /// limit, data that is not base64, or bytes that do not match the recorded size or
    /// SHA-256 (the file is damaged).
    Attachments(AttachmentsError),
}

impl fmt::Display for DesignFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Serialize(e) => write!(f, "cannot serialize the design file: {e}"),
            Self::Parse(e) => write!(f, "the design file is not valid: {e}"),
            Self::NotADesignFile { found: Some(other) } => write!(
                f,
                "this is not a Pleochroma design file: its format is '{other}', expected '{DESIGN_FORMAT}'"
            ),
            Self::NotADesignFile { found: None } => write!(
                f,
                "this is not a Pleochroma design file: the 'format' key is missing"
            ),
            Self::MissingVersion => write!(f, "the design file's 'version' key is missing"),
            Self::InvalidVersion(v) => write!(f, "the design file's 'version' {v} is invalid"),
            Self::UnsupportedVersion { found, supported } => write!(
                f,
                "this design was made by a newer Pleochroma (file version {found}; this one reads up to {supported}); update Pleochroma to open it"
            ),
            Self::TierMissingGeometry { index } => {
                write!(f, "tier {} has no angle_deg or indices recorded", index + 1)
            }
            Self::ConcaveTierMissingGeometry { index } => write!(
                f,
                "concave tier {} has no tool code or diameter recorded",
                index + 1
            ),
            Self::UnsupportedConcaveFrame { frame } if frame.is_empty() => write!(
                f,
                "the design has concave tiers but no 'concave_frame'; this Pleochroma reads frames '{CONCAVE_FRAME_V0}' and '{CONCAVE_FRAME_V1}'"
            ),
            Self::UnsupportedConcaveFrame { frame } => write!(
                f,
                "the design's concave frame '{frame}' is unknown; this Pleochroma reads frames '{CONCAVE_FRAME_V0}' and '{CONCAVE_FRAME_V1}'; update Pleochroma to open it"
            ),
            Self::DuplicateTierId(id) => write!(f, "tier_id {id} is used by more than one tier"),
            Self::InvalidField { field, reason } => write!(f, "'{field}' is invalid: {reason}"),
            Self::Attachments(e) => write!(f, "the design file's attachments are invalid: {e}"),
        }
    }
}

impl std::error::Error for DesignFileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Serialize(e) => Some(e),
            Self::Parse(e) => Some(e),
            Self::Attachments(e) => Some(e),
            _ => None,
        }
    }
}

/// The kind of document a file holds, as far as its header or name shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileKind {
    /// A self-contained design file (`format = "pleochroma-design"`).
    Design,
    /// Anything else.
    Unknown,
}

/// The two header keys. Every other key is ignored here.
#[derive(Debug, Default, serde::Deserialize)]
struct Header {
    format: Option<String>,
    version: Option<i64>,
}

/// The byte offset of the first table header line: everything before it holds the
/// top-level keys.
fn header_end(text: &str) -> usize {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') {
            return offset;
        }
        offset += line.len();
    }
    text.len()
}

/// Reads the header keys: the part before the first table is tried first, so the
/// header stays readable when the rest of the file is truncated or broken.
fn read_header(text: &str) -> Result<Header, toml::de::Error> {
    if let Some(prefix) = text.get(..header_end(text))
        && let Ok(header) = toml::from_str::<Header>(prefix)
    {
        return Ok(header);
    }
    toml::from_str::<Header>(text)
}

fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Judges the header of `text` and returns its version.
///
/// # Errors
///
/// [`DesignFileError::NotADesignFile`] for another or no format,
/// [`DesignFileError::MissingVersion`], [`DesignFileError::InvalidVersion`] and
/// [`DesignFileError::UnsupportedVersion`] (a newer major version) for the version, or
/// [`DesignFileError::Parse`] when not even the header is TOML.
pub fn check_header(text: &str) -> Result<u32, DesignFileError> {
    let header = read_header(strip_bom(text)).map_err(DesignFileError::Parse)?;
    if !header.format.as_deref().is_some_and(is_design_format) {
        return Err(DesignFileError::NotADesignFile {
            found: header.format,
        });
    }
    match header.version {
        None => Err(DesignFileError::MissingVersion),
        Some(v) if v > i64::from(DESIGN_VERSION_TARGET_KINDS) => {
            Err(DesignFileError::UnsupportedVersion {
                found: v,
                supported: DESIGN_VERSION_TARGET_KINDS,
            })
        }
        Some(v) if v < 1 => Err(DesignFileError::InvalidVersion(v)),
        Some(v) => u32::try_from(v).map_err(|_| DesignFileError::InvalidVersion(v)),
    }
}

/// Checks `[meta]` and `[[attachments]]`: sizes, formats, unique names and, for every
/// attachment, that the bytes match the recorded size and SHA-256.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] for `[meta]`, [`DesignFileError::Attachments`] for
/// the attachments.
pub fn validate_extras(file: &DesignFile) -> Result<(), DesignFileError> {
    file.meta
        .validate()
        .map_err(|(field, reason)| DesignFileError::InvalidField { field, reason })?;
    validate_attachments(&file.attachments).map_err(DesignFileError::Attachments)
}

/// Checks the parts of a parsed document no field type can express.
///
/// That is the gear, the tier
/// count, the concave frame, the tiers' geometry and ids, every number that feeds the solver
/// (see `check_numbers`: finite, and within the `.asc` reader's ranges for the refractive
/// index and the symmetry order; `[source]`, `[render_effects]` and `[crystal_axis_plan]` are
/// not checked), `[meta]` and `[[attachments]]` down to each entry's bytes. `DuplicateTierId`
/// covers the flat tiers only: a repeated concave id, or one that collides with a flat id,
/// is not refused here, and `pleochroma-cut-core` assigns a fresh id.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`], [`DesignFileError::TierMissingGeometry`],
/// [`DesignFileError::ConcaveTierMissingGeometry`],
/// [`DesignFileError::UnsupportedConcaveFrame`], [`DesignFileError::DuplicateTierId`] or
/// [`DesignFileError::Attachments`].
pub fn validate(file: &DesignFile) -> Result<(), DesignFileError> {
    validate_structure(file)?;
    validate_attachments(&file.attachments).map_err(DesignFileError::Attachments)
}

/// Everything [`validate`] checks except the attachments: the document's own tables and
/// `[meta]`.
///
/// For a caller that decodes the attachments itself (see [`attachment_blobs`]) and so must
/// not decode and hash them a second time.
///
/// # Errors
///
/// The same as [`validate`], except [`DesignFileError::Attachments`].
pub fn validate_without_attachments(file: &DesignFile) -> Result<(), DesignFileError> {
    validate_structure(file)
}

fn validate_structure(file: &DesignFile) -> Result<(), DesignFileError> {
    let teeth = file.schedule.gear_teeth.unsigned_abs();
    if teeth == 0 || teeth > AscParseError::MAX_GEAR_TEETH {
        return Err(DesignFileError::InvalidField {
            field: "schedule.gear_teeth",
            reason: format!(
                "{} is not between 1 and {}",
                file.schedule.gear_teeth,
                AscParseError::MAX_GEAR_TEETH
            ),
        });
    }
    let tier_count = file.tiers.len() + file.concave_tiers.len();
    if tier_count > MAX_DESIGN_TIERS {
        return Err(DesignFileError::InvalidField {
            field: "tiers",
            reason: format!("{tier_count} tiers; a design holds at most {MAX_DESIGN_TIERS}"),
        });
    }
    let frame_known =
        file.concave_frame == CONCAVE_FRAME_V0 || file.concave_frame == CONCAVE_FRAME_V1;
    if !frame_known && (!file.concave_tiers.is_empty() || !file.concave_frame.is_empty()) {
        return Err(DesignFileError::UnsupportedConcaveFrame {
            frame: file.concave_frame.clone(),
        });
    }
    for (index, tier) in file.concave_tiers.iter().enumerate() {
        if tier.tool.trim().is_empty() || !crate::limits::in_range(tier.diameter_ratio) {
            return Err(DesignFileError::ConcaveTierMissingGeometry { index });
        }
    }
    let mut seen = BTreeSet::new();
    for (index, tier) in file.tiers.iter().enumerate() {
        if tier.angle_deg.is_none() || tier.indices.is_none() {
            return Err(DesignFileError::TierMissingGeometry { index });
        }
        if let Some(id) = tier.tier_id
            && !seen.insert(id)
        {
            return Err(DesignFileError::DuplicateTierId(id));
        }
    }
    check_numbers(file)?;
    file.meta
        .validate()
        .map_err(|(field, reason)| DesignFileError::InvalidField { field, reason })
}

/// Reads the header, the document and everything [`validate_structure`] checks, leaving
/// the attachments' bytes to the caller.
///
/// # Errors
///
/// See [`DesignFileError`]; the header is judged first; the attachments are left undecoded and
/// unchecked.
pub fn parse_structure(text: &str) -> Result<DesignFile, DesignFileError> {
    let text = strip_bom(text);
    check_header(text)?;
    let mut file: DesignFile = toml::from_str(text).map_err(DesignFileError::Parse)?;
    validate_structure(&file)?;
    // A legacy `format` name is saved back under the current one.
    file.format = DESIGN_FORMAT.to_string();
    Ok(file)
}

/// Parses and validates the text of a design file. Every attachment is decoded and its
/// SHA-256 checked once, and the bytes are dropped; a caller that wants them uses
/// [`parse_verified`].
///
/// # Errors
///
/// See [`DesignFileError`]; the header is judged first.
pub fn parse(text: &str) -> Result<DesignFile, DesignFileError> {
    let file = parse_structure(text)?;
    validate_attachments(&file.attachments).map_err(DesignFileError::Attachments)?;
    Ok(file)
}

/// [`parse`] that also returns the decoded attachments, in file order.
///
/// Each entry is decoded
/// and its SHA-256 checked once, and that pass produces the blobs, whose names are always
/// ones the writer accepts (see [`attachment_blobs`]). The file's own `attachments` tables
/// stay as read.
///
/// # Errors
///
/// The same as [`parse`].
pub fn parse_verified(text: &str) -> Result<(DesignFile, Vec<AttachmentBlob>), DesignFileError> {
    let file = parse_structure(text)?;
    let blobs = attachment_blobs(&file.attachments).map_err(DesignFileError::Attachments)?;
    Ok((file, blobs))
}

/// Serialises a design file to deterministic TOML text (LF line endings, header first).
///
/// The document is checked first: the tables and numbers [`validate`] checks, `[meta]`, and
/// the `[[attachments]]` array without decoding it (see below), and `format` and `version`
/// must be ones the reader accepts, the version no lower than [`DesignFile::needed_version`].
/// The writer also refuses a `refractive_index_override` that is not above 1, a concave tier
/// whose `diameter_ratio` is not positive, and a `concave_frame` without concave tiers; the
/// reader does not. A file this function writes from tables built by
/// [`DesignFile::with_attachments`] opens again. A hand-edited attachment table is checked
/// for size and hash shape only, not decoded and hashed again; [`validate`] checks the bytes.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] and the other validation variants for a document the
/// reader would refuse, [`DesignFileError::Attachments`] for an attachment entry it would
/// refuse; [`DesignFileError::Serialize`], in practice unreachable for the named fields.
pub fn to_string(file: &DesignFile) -> Result<String, DesignFileError> {
    check_writable_header(file)?;
    validate_structure(file)?;
    check_writable_numbers(file)?;
    check_attachments_encoded(&file.attachments, NameRules::Write)
        .map_err(DesignFileError::Attachments)?;
    toml::to_string_pretty(file).map_err(DesignFileError::Serialize)
}

/// Serialises a document [`parse_structure`] read, for storing it with fewer attachments.
///
/// It checks the structure and that the attachment entries are well formed, then writes
/// the document. It deliberately skips the checks only [`to_string`]'s writer enforces
/// (the writable header, the writable numbers and the portable attachment names): it stores
/// a document the reader accepted, and a stored file must not fail for a rule only the
/// editor's writer applies.
/// `unknown` keys and the version as read are kept, and the header comes first.
///
/// # Errors
///
/// The validation variants of [`DesignFileError`] for a document the reader would refuse,
/// [`DesignFileError::Attachments`] for an entry it would refuse, and
/// [`DesignFileError::Serialize`], in practice unreachable for the named fields.
pub fn to_string_as_read(file: &DesignFile) -> Result<String, DesignFileError> {
    validate_structure(file)?;
    check_attachments_encoded(&file.attachments, NameRules::Read)
        .map_err(DesignFileError::Attachments)?;
    toml::to_string_pretty(file).map_err(DesignFileError::Serialize)
}

/// The `format` and `version` of a document about to be written: the format a reader knows,
/// and a version from the lowest that can hold the content up to the newest this build reads.
fn check_writable_header(file: &DesignFile) -> Result<(), DesignFileError> {
    if file.format != DESIGN_FORMAT {
        return Err(DesignFileError::InvalidField {
            field: "format",
            reason: format!("'{}' is not the design file format", file.format),
        });
    }
    if !file.concave_frame.is_empty() && file.concave_tiers.is_empty() {
        return Err(DesignFileError::InvalidField {
            field: "concave_frame",
            reason: format!(
                "'{}' is set but the design has no concave tiers",
                file.concave_frame
            ),
        });
    }
    let needed = file.needed_version();
    if file.version < needed || file.version > DESIGN_VERSION_TARGET_KINDS {
        return Err(DesignFileError::InvalidField {
            field: "version",
            reason: format!(
                "{} is not between {needed}, the lowest version that can hold this document, \
                 and {DESIGN_VERSION_TARGET_KINDS}, the newest this build reads",
                file.version
            ),
        });
    }
    Ok(())
}

/// Tells a design file from anything else by its content.
///
/// Reads only the header: `format = "pleochroma-design"` (or the legacy
/// `"indicatrix-design"`) is a [`FileKind::Design`]; anything else (including bytes that
/// are not UTF-8 TOML) is [`FileKind::Unknown`].
#[must_use]
pub fn detect_kind(bytes: &[u8]) -> FileKind {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return FileKind::Unknown;
    };
    let Ok(header) = read_header(strip_bom(text)) else {
        return FileKind::Unknown;
    };
    if header.format.as_deref().is_some_and(is_design_format) {
        FileKind::Design
    } else {
        FileKind::Unknown
    }
}

/// [`detect_kind`] for the first bytes of a file: a character cut off at their end is left out.
#[must_use]
pub fn detect_kind_of_head(head: &[u8]) -> FileKind {
    match std::str::from_utf8(head) {
        Err(error) if error.error_len().is_none() => detect_kind(&head[..error.valid_up_to()]),
        _ => detect_kind(head),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::tests::{raw_text, sample},
        *,
    };

    #[test]
    fn a_head_that_ends_inside_a_character_is_still_a_design_file() {
        let mut text = raw_text(&sample());
        let first_table = text.find("\n[").expect("a table") + 1;
        text.insert_str(first_table, "# Caf\u{e9}\n");
        let letter = text.find('\u{e9}').expect("the letter");
        // One byte into the two bytes of the letter.
        let cut_character = letter + 1;
        let after = letter + '\u{e9}'.len_utf8();
        let in_table = after + text[after..].find("\n[").expect("the table") + 4;
        let with_bom = format!("\u{feff}{text}");
        let rows: [(&[u8], FileKind); 8] = [
            (text.as_bytes(), FileKind::Design),
            (&text.as_bytes()[..cut_character], FileKind::Design),
            (&text.as_bytes()[..in_table], FileKind::Design),
            (b"\xFF\xFE", FileKind::Unknown),
            (
                b"format = \"pleochroma-design\"\n\xFF\nversion = 1\n",
                FileKind::Unknown,
            ),
            (b"title = \"x\"\n", FileKind::Unknown),
            (b"", FileKind::Unknown),
            (with_bom.as_bytes(), FileKind::Design),
        ];
        for (number, (head, expected)) in rows.into_iter().enumerate() {
            assert_eq!(detect_kind_of_head(head), expected, "row {number}");
        }
    }

    /// `to_string_as_read` stores a document the reader accepted: unknown
    /// keys and the version as read survive, the header comes first, the result reads back
    /// equal, and a rule only the writer enforces does not refuse it.
    #[test]
    fn to_string_as_read_round_trips_a_read_document() {
        let mut file = sample();
        file.unknown
            .insert("future_top".to_string(), toml::Value::String("kept".into()));
        file.schedule
            .unknown
            .insert("future_schedule".to_string(), toml::Value::Integer(7));
        let text = to_string_as_read(&file).expect("stores");
        assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 1\n"));
        assert_eq!(parse_structure(&text).expect("reads back"), file);

        // A frame without concave tiers: the reader accepts it, the writer refuses it.
        let mut odd = sample();
        odd.concave_frame = CONCAVE_FRAME_V1.to_string();
        assert!(to_string(&odd).is_err());
        let stored = to_string_as_read(&odd).expect("a read document is stored as read");
        assert_eq!(stored, raw_text(&odd));
        assert_eq!(parse_structure(&stored).expect("reads back"), odd);
    }
}
