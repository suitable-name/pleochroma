//! The typed errors of the local importers and of the schedule rebuild.
//!
//! The text of each variant is the message the user has always seen; the reader's own error is
//! kept as the cause ([`std::error::Error::source`]), so a caller can match on it instead of on
//! text (for example `DesignFileError::UnsupportedVersion`).

use super::DesignFileKind;
use pleochroma_formats::{
    asc::{AscParseError, AscWriteError},
    gcs::GcsParseError,
    gem::GemParseError,
    native::design::DesignFileError,
};
use std::{error::Error, fmt, num::ParseFloatError, str::Utf8Error};

/// Why a `.gem`/`.gcs` attachment could not be read as `.asc` text
/// ([`design_file_to_asc_text`](super::design_file_to_asc_text)).
#[derive(Debug)]
#[non_exhaustive]
pub enum ConvertError {
    /// The `.gem` file did not parse; the reader's error is the cause.
    Gem(GemParseError),
    /// The `.gcs` file did not parse; the reader's error is the cause.
    Gcs(GcsParseError),
    /// The file parsed but describes no facets.
    NoFacets(DesignFileKind),
    /// The converted schedule cannot be written as `.asc`; the writer's error is the cause.
    Write(AscWriteError),
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gem(error) => write!(f, "not a readable .gem file: {error}"),
            Self::Gcs(error) => write!(f, "not a readable .gcs file: {error}"),
            Self::NoFacets(kind) => {
                write!(
                    f,
                    "the {} file describes no facets",
                    kind.dotted_extension()
                )
            }
            Self::Write(error) => {
                write!(
                    f,
                    "its cutting instructions cannot be written as .asc: {error}"
                )
            }
        }
    }
}

impl Error for ConvertError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Gem(error) => Some(error),
            Self::Gcs(error) => Some(error),
            Self::NoFacets(_) => None,
            Self::Write(error) => Some(error),
        }
    }
}

/// Why a file could not be read into an [`ImportedAsc`](super::ImportedAsc).
#[derive(Debug)]
#[non_exhaustive]
pub enum ImportError {
    /// The `.asc` text did not parse; the reader's error is the cause.
    Asc(AscParseError),
    /// The bytes of a design file are not UTF-8 text.
    DesignNotUtf8(Utf8Error),
    /// The design file did not read (not a design file, a newer version, a malformed table, a
    /// failed attachment check); the reader's error is the cause.
    Design(DesignFileError),
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Asc(error) => fmt::Display::fmt(error, f),
            Self::DesignNotUtf8(error) => write!(f, "the design file is not UTF-8 text: {error}"),
            Self::Design(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl Error for ImportError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Asc(error) => Some(error),
            Self::DesignNotUtf8(error) => Some(error),
            Self::Design(error) => Some(error),
        }
    }
}

/// Why a stored angle table could not be rebuilt into a schedule.
#[derive(Debug)]
#[non_exhaustive]
pub enum ReconstructError {
    /// The caller's stand-in refractive index is not a finite number above 1.
    StandInRefractiveIndex(f64),
    /// A tier's angle text is not a number.
    AngleNotNumber {
        /// The tier's facet name.
        facet: String,
        /// The tier's position in the table.
        order_index: u32,
        /// The angle text as stored.
        text: String,
    },
    /// The row's refractive index text is not a number; the parse error is the cause.
    RefractiveIndexNotNumber {
        /// The text as stored.
        text: String,
        /// Why it did not parse.
        cause: ParseFloatError,
    },
    /// The row's refractive index is a number that is not finite or not above 1.
    RefractiveIndexOutOfRange {
        /// The text as stored.
        text: String,
    },
    /// The gear-tooth count is zero or beyond the `.asc` reader's limit.
    GearTeeth(i32),
}

impl fmt::Display for ReconstructError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StandInRefractiveIndex(value) => {
                write!(
                    f,
                    "the stand-in refractive index {value} is not a number above 1"
                )
            }
            Self::AngleNotNumber {
                facet,
                order_index,
                text,
            } => write!(
                f,
                "tier '{facet}' (order index {order_index}): angle '{text}' is not a valid number"
            ),
            Self::RefractiveIndexNotNumber { text, .. } => {
                write!(f, "refractive index '{text}' is not a valid number")
            }
            Self::RefractiveIndexOutOfRange { text } => {
                write!(
                    f,
                    "refractive index '{text}' is not a finite number above 1"
                )
            }
            Self::GearTeeth(count) => write!(
                f,
                "gear tooth count {count} is not between 1 and {}",
                AscParseError::MAX_GEAR_TEETH
            ),
        }
    }
}

impl Error for ReconstructError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::RefractiveIndexNotNumber { cause, .. } => Some(cause),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_formats::native::design;

    /// Every variant of the import error shows the message the user has always seen, and
    /// keeps the reader's own error as its cause.
    #[test]
    fn an_import_error_shows_its_message_and_keeps_the_cause() {
        let asc = pleochroma_formats::asc::parse_asc("not an asc file").expect_err("not an .asc");
        let asc_text = asc.to_string();
        let error = ImportError::Asc(asc);
        assert_eq!(error.to_string(), asc_text);
        let cause = error.source().expect("the cause is kept");
        assert!(cause.downcast_ref::<AscParseError>().is_some());

        let utf8 = String::from_utf8(vec![0xFF, 0xFE])
            .expect_err("not UTF-8")
            .utf8_error();
        let error = ImportError::DesignNotUtf8(utf8);
        assert_eq!(
            error.to_string(),
            format!("the design file is not UTF-8 text: {utf8}")
        );
        assert!(error.source().expect("cause").is::<Utf8Error>());

        let design = design::parse_verified("not a design").expect_err("not a design file");
        let design_text = design.to_string();
        let error = ImportError::Design(design);
        assert_eq!(error.to_string(), design_text);
        assert!(error.source().expect("cause").is::<DesignFileError>());
    }

    /// Every variant of the conversion error shows the message the user has always seen,
    /// and keeps the reader's or writer's own error as its cause.
    #[test]
    fn a_convert_error_shows_its_message_and_keeps_the_cause() {
        let gem = pleochroma_formats::gem::parse_gem(&[1, 2, 3]).expect_err("not a .gem");
        let gem_text = format!("not a readable .gem file: {gem}");
        let error = ConvertError::Gem(gem);
        assert_eq!(error.to_string(), gem_text);
        assert!(error.source().expect("cause").is::<GemParseError>());

        let gcs = pleochroma_formats::gcs::parse_gcs_bytes(&[1, 2, 3]).expect_err("not a .gcs");
        let gcs_text = format!("not a readable .gcs file: {gcs}");
        let error = ConvertError::Gcs(gcs);
        assert_eq!(error.to_string(), gcs_text);
        assert!(error.source().expect("cause").is::<GcsParseError>());

        let error = ConvertError::NoFacets(DesignFileKind::Gem);
        assert_eq!(error.to_string(), "the .gem file describes no facets");
        assert!(error.source().is_none());
    }

    /// Every variant of the rebuild error shows its message, and a number that did not
    /// parse keeps the parse error as its cause.
    #[test]
    fn a_reconstruct_error_shows_its_message_and_keeps_the_cause() {
        let parse = "x".parse::<f64>().expect_err("not a number");
        let cases = [
            (
                ReconstructError::StandInRefractiveIndex(0.5),
                "the stand-in refractive index 0.5 is not a number above 1".to_owned(),
            ),
            (
                ReconstructError::AngleNotNumber {
                    facet: "P2".to_owned(),
                    order_index: 3,
                    text: "abc".to_owned(),
                },
                "tier 'P2' (order index 3): angle 'abc' is not a valid number".to_owned(),
            ),
            (
                ReconstructError::RefractiveIndexNotNumber {
                    text: "x".to_owned(),
                    cause: parse,
                },
                "refractive index 'x' is not a valid number".to_owned(),
            ),
            (
                ReconstructError::RefractiveIndexOutOfRange {
                    text: "0.9".to_owned(),
                },
                "refractive index '0.9' is not a finite number above 1".to_owned(),
            ),
            (
                ReconstructError::GearTeeth(0),
                format!(
                    "gear tooth count 0 is not between 1 and {}",
                    AscParseError::MAX_GEAR_TEETH
                ),
            ),
        ];
        for (error, text) in &cases {
            assert_eq!(&error.to_string(), text);
        }
        assert!(cases[2].0.source().expect("cause").is::<ParseFloatError>());
        assert!(cases[0].0.source().is_none());
    }
}
