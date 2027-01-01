//! The view of a render job in the live picture: its banner texts and the ways it ends.
//!
//! The desktop's Load Job View and the browser's Load View share these.

/// Why a job view ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    /// The person pressed Back to My View.
    BackToMyView,
    /// A design is opening (the caller shows its saved lighting next).
    DesignOpened,
    /// A library row was selected (the caller claims the viewport next).
    LibrarySelected,
    /// The editor changed the design, or the picture was handed back to the editor's design.
    EditorEdit,
    /// A saved lighting was applied or a lighting was chosen: a new look.
    LightingChosen,
    /// The job whose view shows is gone.
    JobDeleted,
}

impl EndReason {
    /// Whether the open design's saved lighting shows again after this ending.
    ///
    /// A design opening shows the lighting of the design it opens itself, and a chosen lighting is
    /// the new normal look; every other ending leaves the design as it was.
    #[must_use]
    pub const fn shows_design_lighting_again(self) -> bool {
        !matches!(self, Self::DesignOpened | Self::LightingChosen)
    }
}

/// The banner's title for job `number`: its id.
#[must_use]
pub fn title_text(number: impl std::fmt::Display) -> String {
    format!("Showing the view of job {number}")
}

/// The banner's subtitle: the design and the material, and for a video what it shows.
#[must_use]
pub fn subtitle_text(design: &str, material: &str, video: bool) -> String {
    let mut parts: Vec<&str> = [design.trim(), material.trim()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();
    if video {
        parts.push("tilt video, shown face up");
    }
    parts.join(" \u{b7} ")
}
