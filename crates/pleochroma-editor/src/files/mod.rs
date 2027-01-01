//! Pure helpers for opening and saving designs by name and content.
//!
//! - [`InputFileKind::classify`] and [`InputFileKind::from_file_name`] identify files.
//! - [`convert_foreign_design`] converts GEM and GCS bytes to ASC text.
//! - [`suggested_asc_file_name`], [`cutting_sheet_file_name`],
//!   [`cutting_sheet_pdf_file_name`] and [`diagram_file_name`] suggest save names.
//! - [`headers_with_closure_marker`] updates the closure warning for a save.
//! - [`write_refusal`] and [`converted_refusal`] word the refusals every program shares.

use pleochroma_formats::{
    asc::{AscSchedule, AscWriteError, is_marker_header, to_asc_string},
    gcs::{GcsParseError, GcsTierFrosting, gcs_frosting, gcs_to_asc_schedule, parse_gcs_bytes},
    gem::{GemParseError, gem_to_asc_schedule, parse_gem},
    native::design::{
        DESIGN_READ_EXTENSIONS, FileKind, MAX_FILE_STEM_CHARS, detect_kind, portable_file_stem,
    },
};

/// The leading header used for a confirmed write of an open design.
pub use pleochroma_formats::asc::NOT_CLOSED_SOLID_MARKER;

#[cfg(test)]
mod tests;

/// What an opened or dropped file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputFileKind {
    /// `.asc` cutting instructions.
    Asc,
    /// A self-contained design file: `.psdd`.
    Design,
    /// `GemCAD`'s binary `.gem` save file.
    Gem,
    /// Gem Cut Studio's `.gcs` file.
    Gcs,
    /// A Radiance `.hdr` environment map (lighting, not a design).
    Hdr,
}

impl InputFileKind {
    /// The kind `file_name` names (case-insensitive), or `None` for a file this app
    /// does not open. `.psdd` is a [`Self::Design`] (listed in
    /// [`DESIGN_READ_EXTENSIONS`]); any other `.toml` is not opened.
    #[must_use]
    pub fn from_file_name(file_name: &str) -> Option<Self> {
        let lower = file_name.to_ascii_lowercase();
        let extension = lower.rsplit_once('.').map(|(_, ext)| ext)?;
        match extension {
            "asc" => Some(Self::Asc),
            ext if DESIGN_READ_EXTENSIONS.contains(&ext) => Some(Self::Design),
            "gem" => Some(Self::Gem),
            "gcs" => Some(Self::Gcs),
            "hdr" => Some(Self::Hdr),
            _ => None,
        }
    }

    /// The kind of the file called `file_name` holding `bytes`, or `None` for a file
    /// the app does not open.
    ///
    /// `.hdr`, `.asc`, `.gem` and `.gcs` are judged by name. A design file name
    /// (`.psdd`) stays a [`Self::Design`] whatever its header says, so the loader's own
    /// error message names what is wrong with it. A `.toml` file is a [`Self::Design`]
    /// only when its header ([`detect_kind`]) says it is one; any other `.toml` is not
    /// opened.
    #[must_use]
    pub fn classify(file_name: &str, bytes: &[u8]) -> Option<Self> {
        let by_name = Self::from_file_name(file_name);
        if by_name.is_none()
            && file_name.to_ascii_lowercase().ends_with(".toml")
            && detect_kind(bytes) == FileKind::Design
        {
            return Some(Self::Design);
        }
        by_name
    }

    /// Whether this kind describes a design (as opposed to an environment map).
    #[must_use]
    pub const fn is_design(self) -> bool {
        !matches!(self, Self::Hdr)
    }
}

/// A `.gem`/`.gcs` design converted to `.asc` cutting instructions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertedDesign {
    /// The proposed ASC name from [`converted_asc_file_name`].
    pub asc_file_name: String,
    /// The cutting instructions as `.asc` text.
    pub asc_text: String,
    /// What the reader and converter noted (a `.gem` preform section that is not
    /// converted, `.gcs` hidden or guide tiers, a missing refractive index, unknown
    /// `.gcs` elements). Empty for a clean file.
    pub warnings: Vec<String>,
    /// What a `.gcs` file states as frosted, by tier position and facet slot of the
    /// converted schedule (`.asc` has no notation for it). Empty for a `.gem` and for a
    /// `.gcs` that frosts nothing. Apply it with `Design::apply_imported_frosting` once the
    /// design is built from `asc_text`.
    pub frosting: Vec<(usize, GcsTierFrosting)>,
}

/// Take the final component after either path separator and replace its last
/// extension with `.asc`. A missing stem gives `design.asc`.
#[must_use]
pub fn converted_asc_file_name(file_name: &str) -> String {
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
    if stem.is_empty() {
        "design.asc".to_owned()
    } else {
        format!("{stem}.asc")
    }
}

/// Convert a `.gem` or `.gcs` design to ASC text.
///
/// The reader's warnings stay in order and any GCS frosting is kept separately.
/// Line breaks in headers, footnotes, labels and notes become spaces before the
/// ASC writer encodes label tokens.
///
/// # Errors
///
/// Names the file for an unsupported kind, the format for a parse failure or
/// a design without facets, and the writer's reason for an invalid schedule.
pub fn convert_foreign_design(
    file_name: &str,
    kind: InputFileKind,
    bytes: &[u8],
) -> Result<ConvertedDesign, String> {
    convert(file_name, kind, bytes).map_err(|error| error.to_string())
}

/// Said when the open design cannot be written as a file of `extension` (".asc", ".gcs").
///
/// `error` is the writer's.
#[must_use]
pub fn write_refusal(extension: &str, error: &impl std::fmt::Display) -> String {
    format!("Cannot write this design as {extension}: {error}")
}

/// Said when the `.asc` text a `.gem` or `.gcs` was converted to does not parse.
///
/// It follows the file's name.
#[must_use]
pub fn converted_refusal(error: &impl std::fmt::Display) -> String {
    format!("the converted design does not parse: {error}")
}

#[derive(Debug)]
enum ConversionError<'a> {
    Unsupported(&'a str),
    Gem(GemParseError),
    Gcs(GcsParseError),
    NoFacets(&'static str),
    Write(AscWriteError),
}

impl std::fmt::Display for ConversionError<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(name) => write!(f, "'{name}' is not a .gem or .gcs design"),
            Self::Gem(error) => write!(f, "not a readable .gem file: {error}"),
            Self::Gcs(error) => write!(f, "not a readable .gcs file: {error}"),
            Self::NoFacets(extension) => write!(f, "the {extension} file describes no facets"),
            Self::Write(error) => {
                write!(
                    f,
                    "its cutting instructions cannot be written as .asc: {error}"
                )
            }
        }
    }
}

impl std::error::Error for ConversionError<'_> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Gem(error) => Some(error),
            Self::Gcs(error) => Some(error),
            Self::Write(error) => Some(error),
            Self::Unsupported(_) | Self::NoFacets(_) => None,
        }
    }
}

fn convert<'a>(
    file_name: &'a str,
    kind: InputFileKind,
    bytes: &[u8],
) -> Result<ConvertedDesign, ConversionError<'a>> {
    let (mut schedule, frosting, extension) = match kind {
        InputFileKind::Gem => {
            let mut design = parse_gem(bytes).map_err(ConversionError::Gem)?;
            // Normalize before grouping so each label stays on its own facet.
            for facet in &mut design.facets {
                if let Some(name) = &mut facet.name {
                    flatten(name);
                }
            }
            (gem_to_asc_schedule(&design), Vec::new(), ".gem")
        }
        InputFileKind::Gcs => {
            let mut design = parse_gcs_bytes(bytes).map_err(ConversionError::Gcs)?;
            for tier in &mut design.tiers {
                flatten(&mut tier.name);
            }
            (gcs_to_asc_schedule(&design), gcs_frosting(&design), ".gcs")
        }
        _ => return Err(ConversionError::Unsupported(file_name)),
    };
    if schedule.tiers.iter().all(|tier| tier.indices.is_empty()) {
        return Err(ConversionError::NoFacets(extension));
    }
    flatten_line_breaks(&mut schedule);
    let asc_text = to_asc_string(&schedule).map_err(ConversionError::Write)?;
    Ok(ConvertedDesign {
        asc_file_name: converted_asc_file_name(file_name),
        asc_text,
        warnings: schedule.warnings,
        frosting,
    })
}

fn flatten_line_breaks(schedule: &mut AscSchedule) {
    for line in schedule.headers.iter_mut().chain(&mut schedule.footnotes) {
        flatten(line);
    }
    for tier in &mut schedule.tiers {
        flatten(&mut tier.notes);
    }
}

fn flatten(text: &mut String) {
    if !text.contains(['\r', '\n']) {
        return;
    }
    let mut after_break = false;
    let mut line = String::with_capacity(text.len());
    for c in text.chars() {
        let breaks_line = matches!(c, '\r' | '\n');
        if !breaks_line || !after_break {
            line.push(if breaks_line { ' ' } else { c });
        }
        after_break = breaks_line;
    }
    *text = line;
}

/// The highest number [`unused_file_name`] counts to.
const LAST_NUMBERED_NAME: u32 = 999;

/// A portable stem of at most 120 characters.
///
/// The character rule is [`portable_file_stem`]; an empty stem becomes `design`.
#[must_use]
pub fn sanitize_file_name(title: &str) -> String {
    let name = portable_file_stem(title, MAX_FILE_STEM_CHARS);
    if name.is_empty() {
        return "design".to_owned();
    }
    name
}

/// The first name for `stem` with `extension` that `is_taken` does not report.
///
/// The stem is made safe with [`sanitize_file_name`] before the extension goes back on; a
/// taken name gets " (2)", " (3)" and so on, and the stem gives way so that stem and number
/// stay within 120 characters. An empty `extension` adds none. When every number up to 999 is
/// taken the unnumbered name is returned, and the save dialog asks before it replaces a file.
#[must_use]
pub fn unused_file_name(stem: &str, extension: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let stem = sanitize_file_name(stem);
    let extension = if extension.is_empty() {
        String::new()
    } else {
        format!(".{}", sanitize_file_name(extension))
    };
    let first = format!("{stem}{extension}");
    if !is_taken(&first) {
        return first;
    }
    (2..=LAST_NUMBERED_NAME)
        .map(|number| {
            let suffix = format!(" ({number})");
            let base: String = stem
                .chars()
                .take(MAX_FILE_STEM_CHARS - suffix.len())
                .collect();
            let base = base.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
            format!("{base}{suffix}{extension}")
        })
        .find(|name| !is_taken(name))
        .unwrap_or(first)
}

/// The recorded name takes precedence. Otherwise use the first nonblank header that is no
/// marker as a sanitized stem, or `edited_design.asc` if there is none.
#[must_use]
pub fn suggested_asc_file_name(asc_filename: Option<&str>, headers: &[String]) -> String {
    if let Some(name) = asc_filename {
        return name.to_owned();
    }
    headers
        .iter()
        .find(|header| !header.trim().is_empty() && !is_marker_header(header))
        .map_or_else(
            || "edited_design.asc".to_owned(),
            |header| format!("{}.asc", sanitize_file_name(header)),
        )
}

/// Strip just the final `.asc` extension, in any ASCII case.
fn asc_stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("asc") => stem,
        _ => name,
    }
}

/// The HTML cutting-sheet name derived from the ASC stem.
#[must_use]
pub fn cutting_sheet_file_name(asc_file_name: &str) -> String {
    format!("{}_cutting_sheet.html", asc_stem(asc_file_name))
}

/// The PDF cutting-sheet name derived from the ASC stem.
#[must_use]
pub fn cutting_sheet_pdf_file_name(asc_file_name: &str) -> String {
    format!("{}_cutting_sheet.pdf", asc_stem(asc_file_name))
}

/// The PNG diagram name derived from the ASC stem.
#[must_use]
pub fn diagram_file_name(asc_file_name: &str) -> String {
    format!("{}_diagram.png", asc_stem(asc_file_name))
}

/// The title and the other header lines, markers included, in their order.
///
/// The title is the first line that is no marker, also a blank one; without such a line it is
/// empty.
#[must_use]
pub fn split_title(headers: &[String]) -> (String, Vec<String>) {
    let mut other = headers.to_vec();
    let title = headers
        .iter()
        .position(|header| !is_marker_header(header))
        .map_or_else(String::new, |at| other.remove(at));
    (title, other)
}

/// The headers for a typed title and typed other lines: leading markers first, then the title.
///
/// A blank title with nothing behind it is not written. With lines behind it, it is written as
/// an empty line, so the next line does not become the title.
#[must_use]
pub fn join_title(title: &str, mut other: Vec<String>) -> Vec<String> {
    let leading = other
        .iter()
        .take_while(|line| is_marker_header(line))
        .count();
    let rest = other.split_off(leading);
    let mut headers = other;
    if !title.is_empty() || !rest.is_empty() {
        headers.push(title.to_owned());
    }
    headers.extend(rest);
    headers
}

/// Return the headers to write for the current closure result.
///
/// Replace consecutive leading markers with one current reason, or remove them
/// when the design closes. Leave user text and interior markers in place.
#[must_use]
pub fn headers_with_closure_marker(headers: &[String], problem: Option<&str>) -> Vec<String> {
    let remaining = headers.iter().skip_while(|header| {
        header
            .strip_prefix(NOT_CLOSED_SOLID_MARKER)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with(" -- "))
    });
    problem
        .map(|message| format!("{NOT_CLOSED_SOLID_MARKER} -- {message}"))
        .into_iter()
        .chain(remaining.cloned())
        .collect()
}
