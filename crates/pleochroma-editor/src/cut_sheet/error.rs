//! Why a cutting sheet or diagram could not be made.

use pleochroma::geometry::stone_metrics::SolidIncompleteReason;
use pleochroma_cut_core::{Design, SolveMismatch, design::ConcaveResolveError};
use pleochroma_solid::{
    diagram2d::{DiagramError, VectorViewError},
    mesh_cache::FacetCountError,
    raster::FrameSizeError,
};
use pleochroma_text::TextError;
use std::fmt;

/// The message a sheet gives for a design that does not close to a solid.
pub(super) const NOT_CLOSED: &str =
    "This design does not currently close to a solid -- nothing to draw.";

/// The error of the cutting sheet and diagram exports.
#[derive(Debug, Clone, PartialEq)]
pub enum SheetError {
    /// `solved` does not have one entry per tier of the design.
    Solve(SolveMismatch),
    /// The solve failed, contains a nonfinite mast or exceeds the plane limit.
    Unresolved,
    /// A concave tier could not be resolved or cut. The HTML sheet names the cause
    /// in place of its views. Other exports return the error.
    Concave(ConcaveResolveError),
    /// Reconstruction stopped before the flat stone could be classified.
    Incomplete(SolidIncompleteReason),
    /// A font needed to measure or draw the sheet or diagram could not be opened,
    /// or the sheet's font could not be embedded in the HTML or PDF.
    Font(String),
    /// The design's planes do not close to a solid, so the template's four views would be
    /// empty. The PDF is not written; the HTML sheet prints a notice in their place.
    NotClosed,
    /// The views could not be drawn although the stone closes: a coordinate of the stone is not
    /// finite, the placement scale is not a positive number, or the frame has nothing to show.
    /// The sheet is refused rather than written with views that are wrong or missing.
    Drawing(VectorViewError),
    /// The raster renderer refused the mesh or the requested image size.
    Raster(DiagramError),
    /// The PNG encoder could not write the picture.
    Image(String),
}

impl SheetError {
    /// Measurement can stop with the same reconstruction error on a purely flat design.
    /// Attribute it to concave cuts only when the design has them.
    pub(super) fn geometry(design: &Design, error: ConcaveResolveError) -> Self {
        match error {
            ConcaveResolveError::Incomplete(reason) if design.concave_tiers.is_empty() => {
                Self::Incomplete(reason)
            }
            other => Self::from(other),
        }
    }
}

impl fmt::Display for SheetError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Solve(mismatch) => mismatch.fmt(formatter),
            Self::Unresolved => formatter.write_str(
                "Some tier depths are unavailable. Check the design and solve it before exporting.",
            ),
            Self::Concave(error) => write!(formatter, "the concave tiers cannot be cut: {error}"),
            Self::Incomplete(reason) => {
                write!(formatter, "the stone could not be reconstructed: {reason}")
            }
            Self::Font(reason) => {
                write!(formatter, "the sheet's font cannot be embedded: {reason}")
            }
            Self::NotClosed => formatter.write_str(NOT_CLOSED),
            Self::Drawing(error) => write!(
                formatter,
                "The views of this design cannot be drawn: {error}."
            ),
            Self::Raster(error) => write!(formatter, "the diagram cannot be drawn: {error}"),
            Self::Image(error) => write!(formatter, "the picture cannot be encoded: {error}"),
        }
    }
}

impl std::error::Error for SheetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Solve(error) => Some(error),
            Self::Concave(error) => Some(error),
            Self::Drawing(error) => Some(error),
            Self::Raster(error) => Some(error),
            Self::Unresolved
            | Self::Incomplete(_)
            | Self::NotClosed
            | Self::Font(_)
            | Self::Image(_) => None,
        }
    }
}

impl From<ConcaveResolveError> for SheetError {
    fn from(error: ConcaveResolveError) -> Self {
        Self::Concave(error)
    }
}

impl From<FacetCountError> for SheetError {
    fn from(error: FacetCountError) -> Self {
        Self::Raster(error.into())
    }
}

impl From<FrameSizeError> for SheetError {
    fn from(error: FrameSizeError) -> Self {
        Self::Raster(error.into())
    }
}

impl From<SolveMismatch> for SheetError {
    fn from(mismatch: SolveMismatch) -> Self {
        Self::Solve(mismatch)
    }
}

impl From<TextError> for SheetError {
    fn from(error: TextError) -> Self {
        Self::Font(error.to_string())
    }
}

impl From<VectorViewError> for SheetError {
    /// A font that cannot be opened is a font failure; the other reasons are drawing errors.
    fn from(error: VectorViewError) -> Self {
        match error {
            VectorViewError::Text => Self::Font(error.to_string()),
            VectorViewError::NothingToDraw
            | VectorViewError::BadScale
            | VectorViewError::NotFinite => Self::Drawing(error),
        }
    }
}
