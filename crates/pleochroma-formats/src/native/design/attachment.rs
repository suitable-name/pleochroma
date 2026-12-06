//! The `[[attachments]]` array of a design file: byte-exact files that cannot be
//! recomputed from the design (a design's PDF, its original `.gem`/`.asc`, its diagram
//! image, anything else the owner attached).
//!
//! In memory an attachment is an [`AttachmentBlob`] (plain bytes); in the file it is an
//! [`AttachmentTable`] carrying the same bytes as one-line standard base64 plus the
//! declared size and SHA-256, both checked on read. The cap on the total payload is
//! [`MAX_ATTACHMENT_BYTES`], enforced identically when writing and reading. The name rules are
//! not: the writer also refuses names that are unsafe to extract on some file systems, while the
//! reader keeps the rules it always had, so a file that opened before still opens.

use super::base64;
use crate::native::sha256_hex;
use std::{collections::BTreeSet, fmt};

/// Upper bound on the summed decoded size of all attachments in one file: 64 MiB.
pub const MAX_ATTACHMENT_BYTES: u64 = 64 * 1024 * 1024;

/// Upper bound on the number of attachments in one file.
pub const MAX_ATTACHMENTS: usize = 1_000;

/// Upper bound on an attachment's name, in bytes of UTF-8.
pub const MAX_ATTACHMENT_NAME_BYTES: usize = 255;

/// Upper bound on an attachment's media type, in bytes.
pub const MAX_ATTACHMENT_MIME_BYTES: usize = 127;

/// What an attachment is for, so a reader can find the design's PDF or diagram image
/// without guessing from the file name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentRole {
    /// The design's diagram picture.
    DiagramImage,
    /// A PDF describing the design (instructions, competition booklet).
    Pdf,
    /// The original `GemCAD` `.gem` file the design was made from.
    Gem,
    /// The original `.asc` text the design was imported from, byte for byte.
    Asc,
    /// Any other file; also what a role this build does not know reads back as in an
    /// [`AttachmentTable`], which keeps the unknown value (see [`AttachmentTable::unknown`]).
    #[default]
    Other,
}

/// One attachment with its bytes, the plain-data form the vault and apps handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentBlob {
    /// File name, unique within a design (e.g. `"design.pdf"`). The reader keeps looser rules
    /// than the writer, so a name read from a file may be unsafe as a path: check it with
    /// [`is_extraction_safe_name`] before using it as one.
    pub name: String,
    /// What the file is for.
    pub role: AttachmentRole,
    /// Media type, e.g. `"application/pdf"`; see [`mime_type_for_name`].
    pub mime_type: String,
    /// The page the file came from, or empty for a locally made file.
    pub source_url: String,
    /// The file's exact bytes.
    pub data: Vec<u8>,
}

impl AttachmentBlob {
    /// A blob with the media type guessed from the name by [`mime_type_for_name`] and
    /// no source URL.
    #[must_use]
    pub fn new(name: impl Into<String>, role: AttachmentRole, data: Vec<u8>) -> Self {
        let name = name.into();
        let mime_type = mime_type_for_name(&name).to_string();
        Self {
            name,
            role,
            mime_type,
            source_url: String::new(),
            data,
        }
    }
}

/// The media type for a file name's extension; `application/octet-stream` when the
/// extension is not one a design normally carries.
#[must_use]
pub fn mime_type_for_name(name: &str) -> &'static str {
    let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
    match extension.to_ascii_lowercase().as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "txt" | "asc" => "text/plain",
        "toml" => "application/toml",
        _ => "application/octet-stream",
    }
}

/// Why one attachment is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AttachmentProblem {
    /// The name is empty.
    EmptyName,
    /// The name is longer than [`MAX_ATTACHMENT_NAME_BYTES`].
    NameTooLong {
        /// The name's length in bytes.
        len: usize,
    },
    /// The name is not a plain file name: it holds a path separator or a control character
    /// (refused on read and on write), or, on write only, a colon, is `.` or `..`, ends in a
    /// dot or a space, or is a reserved device name (`NUL`, `CON.pdf`, `COM1`, ...).
    NameInvalid,
    /// Another attachment has the same name: compared exactly on read, without regard to case
    /// on write.
    DuplicateName,
    /// The media type is too long or not printable ASCII (an empty one is allowed and
    /// means "unknown").
    MimeTypeInvalid,
    /// The declared or actual size alone exceeds [`MAX_ATTACHMENT_BYTES`].
    TooLarge {
        /// The offending size in bytes.
        size: u64,
    },
    /// `data` is not strict padded standard base64.
    BadEncoding,
    /// The declared `size` is not the decoded length.
    SizeMismatch {
        /// The size the file declares.
        declared: u64,
        /// The decoded length.
        actual: u64,
    },
    /// `sha256` is not 64 hexadecimal digits.
    BadHash,
    /// The SHA-256 of the decoded bytes is not the declared `sha256`.
    HashMismatch,
}

impl fmt::Display for AttachmentProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyName => write!(f, "the name is empty"),
            Self::NameTooLong { len } => write!(
                f,
                "the name is {len} bytes; at most {MAX_ATTACHMENT_NAME_BYTES} are allowed"
            ),
            Self::NameInvalid => write!(f, "the name is not a plain file name"),
            Self::DuplicateName => write!(f, "another attachment has the same name"),
            Self::MimeTypeInvalid => write!(f, "the media type is too long or not ASCII"),
            Self::TooLarge { size } => write!(
                f,
                "{size} bytes exceed the {MAX_ATTACHMENT_BYTES}-byte attachment limit"
            ),
            Self::BadEncoding => write!(f, "the data is not valid base64"),
            Self::SizeMismatch { declared, actual } => write!(
                f,
                "the declared size {declared} differs from the decoded size {actual}"
            ),
            Self::BadHash => write!(f, "the sha256 is not 64 hexadecimal digits"),
            Self::HashMismatch => write!(f, "the data does not match its sha256 (file damaged)"),
        }
    }
}

/// One `[[attachments]]` entry as stored: metadata, size, hash and base64 data.
///
/// A `role` this build does not know reads as [`AttachmentRole::Other`] and the raw value is
/// kept in [`Self::unknown`] under `role`; the entry is then written with that raw value, so
/// a save does not turn a newer build's role into `other`.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(from = "AttachmentTableWire")]
pub struct AttachmentTable {
    /// File name, unique within the file.
    pub name: String,
    /// What the file is for. Ignored when writing while [`Self::unknown`] holds a `role`.
    pub role: AttachmentRole,
    /// Media type.
    pub mime_type: String,
    /// Source page URL; omitted when empty.
    pub url: String,
    /// Decoded size in bytes.
    pub size: u64,
    /// Lowercase hexadecimal SHA-256 of the decoded bytes.
    pub sha256: String,
    /// The bytes, standard base64 with padding, on one line.
    pub data: String,
    /// Keys a newer build wrote that this build does not claim, and a `role` this build does
    /// not know; written back as read.
    pub unknown: toml::Table,
}

/// The key of an attachment's role, under which an unknown role is parked in
/// [`AttachmentTable::unknown`].
const ROLE_KEY: &str = "role";

/// What [`AttachmentTable`] is parsed through: the role is held as a loose value so one this
/// build does not know can be parked in `unknown`.
#[derive(serde::Deserialize)]
struct AttachmentTableWire {
    name: String,
    #[serde(default)]
    role: Option<toml::Value>,
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    url: String,
    size: u64,
    sha256: String,
    data: String,
    #[serde(flatten, default)]
    unknown: toml::Table,
}

impl From<AttachmentTableWire> for AttachmentTable {
    fn from(wire: AttachmentTableWire) -> Self {
        let AttachmentTableWire {
            name,
            role,
            mime_type,
            url,
            size,
            sha256,
            data,
            mut unknown,
        } = wire;
        let role = role.map_or(AttachmentRole::Other, |raw| {
            raw.clone()
                .try_into::<AttachmentRole>()
                .unwrap_or_else(|_| {
                    unknown.insert(ROLE_KEY.to_owned(), raw);
                    AttachmentRole::Other
                })
        });
        Self {
            name,
            role,
            mime_type,
            url,
            size,
            sha256,
            data,
            unknown,
        }
    }
}

/// What [`AttachmentTable`] is written through: the same keys in the same order, the role
/// left out while `unknown` carries the raw one.
#[derive(serde::Serialize)]
struct AttachmentTableOut<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<AttachmentRole>,
    mime_type: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a str>,
    size: u64,
    sha256: &'a str,
    data: &'a str,
    #[serde(flatten)]
    unknown: &'a toml::Table,
}

impl serde::Serialize for AttachmentTable {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let out = AttachmentTableOut {
            name: &self.name,
            role: (!self.unknown.contains_key(ROLE_KEY)).then_some(self.role),
            mime_type: &self.mime_type,
            url: (!self.url.is_empty()).then_some(self.url.as_str()),
            size: self.size,
            sha256: &self.sha256,
            data: &self.data,
            unknown: &self.unknown,
        };
        serde::Serialize::serialize(&out, serializer)
    }
}

impl AttachmentTable {
    /// Encodes `blob` (infallible; limits are checked by [`validate_attachments`] when
    /// the file is written or read).
    #[must_use]
    pub fn from_blob(blob: &AttachmentBlob) -> Self {
        Self {
            name: blob.name.clone(),
            role: blob.role,
            mime_type: blob.mime_type.clone(),
            url: blob.source_url.clone(),
            size: blob.data.len() as u64,
            sha256: sha256_hex(&blob.data),
            data: base64::encode(&blob.data),
            unknown: toml::Table::new(),
        }
    }

    /// Decodes the entry, checking the declared size and SHA-256 against the bytes.
    ///
    /// # Errors
    ///
    /// [`AttachmentProblem::TooLarge`], [`AttachmentProblem::BadEncoding`],
    /// [`AttachmentProblem::SizeMismatch`], [`AttachmentProblem::BadHash`] or
    /// [`AttachmentProblem::HashMismatch`].
    pub fn to_blob(&self) -> Result<AttachmentBlob, AttachmentProblem> {
        if self.size > MAX_ATTACHMENT_BYTES {
            return Err(AttachmentProblem::TooLarge { size: self.size });
        }
        self.check_encoded_length()?;
        let data = base64::decode(&self.data).ok_or(AttachmentProblem::BadEncoding)?;
        let actual = data.len() as u64;
        if actual != self.size {
            return Err(AttachmentProblem::SizeMismatch {
                declared: self.size,
                actual,
            });
        }
        self.check_hash_shape()?;
        if !self.sha256.eq_ignore_ascii_case(&sha256_hex(&data)) {
            return Err(AttachmentProblem::HashMismatch);
        }
        Ok(AttachmentBlob {
            name: self.name.clone(),
            role: self.role,
            mime_type: self.mime_type.clone(),
            source_url: self.url.clone(),
            data,
        })
    }

    /// Compares the length of `data` with the length the declared `size` encodes to, before
    /// anything is decoded, so a small declared size over a huge `data` string allocates
    /// nothing.
    ///
    /// The size must already be within [`MAX_ATTACHMENT_BYTES`].
    fn check_encoded_length(&self) -> Result<(), AttachmentProblem> {
        let encoded = self.data.len();
        let expected = usize::try_from(self.size)
            .ok()
            .map(|size| size.div_ceil(3) * 4);
        if expected == Some(encoded) {
            return Ok(());
        }
        if !encoded.is_multiple_of(4) {
            return Err(AttachmentProblem::BadEncoding);
        }
        let padding = self.data.bytes().rev().take_while(|&b| b == b'=').count();
        if padding > 2 {
            return Err(AttachmentProblem::BadEncoding);
        }
        let decoded = (encoded / 4 * 3).saturating_sub(padding);
        Err(AttachmentProblem::SizeMismatch {
            declared: self.size,
            actual: decoded as u64,
        })
    }

    /// `sha256` must be 64 hexadecimal digits.
    fn check_hash_shape(&self) -> Result<(), AttachmentProblem> {
        if self.sha256.len() == 64 && self.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(())
        } else {
            Err(AttachmentProblem::BadHash)
        }
    }

    /// The checks of an entry that need no decoding: the size limit, the length of `data`
    /// against the declared size, and the shape of the hash.
    fn check_shallow(&self) -> Result<(), AttachmentProblem> {
        if self.size > MAX_ATTACHMENT_BYTES {
            return Err(AttachmentProblem::TooLarge { size: self.size });
        }
        self.check_encoded_length()?;
        self.check_hash_shape()
    }
}

/// Why a set of attachments is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AttachmentsError {
    /// More than [`MAX_ATTACHMENTS`] entries.
    TooMany(usize),
    /// The declared sizes sum past [`MAX_ATTACHMENT_BYTES`].
    TotalTooLarge {
        /// The summed size in bytes.
        total: u64,
    },
    /// One entry is refused.
    Entry {
        /// The entry's name (possibly empty or invalid; shown as written).
        name: String,
        /// What is wrong.
        problem: AttachmentProblem,
    },
}

impl fmt::Display for AttachmentsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooMany(n) => write!(f, "{n} attachments; at most {MAX_ATTACHMENTS} are allowed"),
            Self::TotalTooLarge { total } => write!(
                f,
                "the attachments total {total} bytes; at most {MAX_ATTACHMENT_BYTES} are allowed"
            ),
            Self::Entry { name, problem } => write!(f, "attachment '{name}': {problem}"),
        }
    }
}

impl std::error::Error for AttachmentsError {}

/// Which name rules a check of the array applies.
///
/// A file that opened once must open again, so reading keeps the rules the reader always had
/// (no path separator or control character; names that differ only in case are different
/// names). Writing adds the rules that keep a name safe to extract on any file system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NameRules {
    /// The reader's rules.
    Read,
    /// The writer's rules: the reader's, plus no colon, no `.` or `..`, no trailing dot or
    /// space, no Windows device name, and no two names equal without regard to case.
    Write,
}

fn check_name(name: &str, rules: NameRules) -> Result<(), AttachmentProblem> {
    if name.is_empty() {
        Err(AttachmentProblem::EmptyName)
    } else if name.len() > MAX_ATTACHMENT_NAME_BYTES {
        Err(AttachmentProblem::NameTooLong { len: name.len() })
    } else if name
        .chars()
        .any(|c| matches!(c, '/' | '\\') || c.is_control())
        || (rules == NameRules::Write
            && (name.contains(':') || name.ends_with(['.', ' ']) || is_reserved_device_name(name)))
    {
        Err(AttachmentProblem::NameInvalid)
    } else {
        Ok(())
    }
}

/// Whether `name` passes the writer's name rules, so it is safe as a file name anywhere.
///
/// The rules: no path separator, colon or control character, not `.` or `..`, no trailing dot
/// or space, not a Windows device name.
#[must_use]
pub fn is_extraction_safe_name(name: &str) -> bool {
    check_name(name, NameRules::Write).is_ok()
}

/// Whether `name` is a Windows device name (`NUL`, `CON.pdf`, `COM1`, ...), which names the
/// device whatever the extension and the case.
fn is_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let upper = stem.to_ascii_uppercase();
    match upper.as_bytes() {
        b"CON" | b"PRN" | b"AUX" | b"NUL" => true,
        [b'C', b'O', b'M', digit] | [b'L', b'P', b'T', digit] => matches!(*digit, b'1'..=b'9'),
        _ => false,
    }
}

fn check_mime(mime: &str) -> Result<(), AttachmentProblem> {
    let printable = mime.bytes().all(|b| b.is_ascii_graphic() || b == b' ');
    if mime.len() > MAX_ATTACHMENT_MIME_BYTES || !printable {
        Err(AttachmentProblem::MimeTypeInvalid)
    } else {
        Ok(())
    }
}

/// The cheap checks over the whole array: count, names (valid and unique under `rules`; the
/// writer's rules compare without regard to case, since a Windows file system holds `A.pdf` and
/// `a.pdf` as one file), media types and the total of the declared sizes. Nothing is decoded.
fn check_entries(tables: &[AttachmentTable], rules: NameRules) -> Result<(), AttachmentsError> {
    if tables.len() > MAX_ATTACHMENTS {
        return Err(AttachmentsError::TooMany(tables.len()));
    }
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for table in tables {
        let fail = |problem| AttachmentsError::Entry {
            name: table.name.clone(),
            problem,
        };
        check_name(&table.name, rules).map_err(fail)?;
        let key = match rules {
            NameRules::Read => table.name.clone(),
            NameRules::Write => table.name.to_lowercase(),
        };
        if !seen.insert(key) {
            return Err(fail(AttachmentProblem::DuplicateName));
        }
        check_mime(&table.mime_type).map_err(fail)?;
        total = total.saturating_add(table.size);
        if total > MAX_ATTACHMENT_BYTES {
            return Err(AttachmentsError::TotalTooLarge { total });
        }
    }
    Ok(())
}

fn decode_entry(table: &AttachmentTable) -> Result<AttachmentBlob, AttachmentsError> {
    table.to_blob().map_err(|problem| AttachmentsError::Entry {
        name: table.name.clone(),
        problem,
    })
}

/// Checks every entry of the `[[attachments]]` array.
///
/// Count, names (no path separator or control character, unique by exact comparison),
/// media types and the total of the declared sizes against [`MAX_ATTACHMENT_BYTES`] come
/// first, then each entry's encoding, size and SHA-256 by decoding it.
///
/// These are the reader's name rules. The stricter ones the writer applies (colon, `.` and
/// `..`, trailing dot or space, device names, duplicates without regard to case) are not
/// checked here, so a file that opened before still opens.
///
/// # Errors
///
/// [`AttachmentsError`]; the first problem found, in file order.
pub fn validate_attachments(tables: &[AttachmentTable]) -> Result<(), AttachmentsError> {
    check_entries(tables, NameRules::Read)?;
    tables
        .iter()
        .try_for_each(|table| decode_entry(table).map(drop))
}

/// The checks of the `[[attachments]]` array that need no decoding: everything
/// [`validate_attachments`] checks except that each entry's bytes decode and match the
/// declared SHA-256. Entries built by [`AttachmentTable::from_blob`] hold those by
/// construction, so the writer checks the array this way; the reader decodes every entry
/// once (see [`attachment_blobs`]).
///
/// The length of each entry's `data` is compared with its declared size and the hash is
/// checked for shape. The names are held to the writer's rules, which are stricter than the
/// reader's (see [`NameRules`]).
///
/// # Errors
///
/// [`AttachmentsError`]; the first problem found, in file order.
pub(super) fn check_attachments_encoded(
    tables: &[AttachmentTable],
) -> Result<(), AttachmentsError> {
    check_entries(tables, NameRules::Write)?;
    tables.iter().try_for_each(|table| {
        table
            .check_shallow()
            .map_err(|problem| AttachmentsError::Entry {
                name: table.name.clone(),
                problem,
            })
    })
}

/// Encodes `blobs` as `[[attachments]]` entries, in the order given.
#[must_use]
pub fn attachment_tables(blobs: &[AttachmentBlob]) -> Vec<AttachmentTable> {
    blobs.iter().map(AttachmentTable::from_blob).collect()
}

/// Decodes and verifies every entry (see [`validate_attachments`]) into blobs, in file
/// order.
///
/// # Errors
///
/// The same as [`validate_attachments`].
pub fn attachment_blobs(
    tables: &[AttachmentTable],
) -> Result<Vec<AttachmentBlob>, AttachmentsError> {
    check_entries(tables, NameRules::Read)?;
    tables.iter().map(decode_entry).collect()
}
