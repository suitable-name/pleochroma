//! What a row or a state of the coverage tables must see to count.

/// Where `wanted` stands in `options`: the option with exactly this name (letter case ignored),
/// else the first one that contains it. `None` when there is none, or when `wanted` is empty.
#[must_use]
pub fn option_named(options: &[String], wanted: &str) -> Option<usize> {
    if wanted.is_empty() {
        return None;
    }
    let low = wanted.to_lowercase();
    options
        .iter()
        .position(|option| option.to_lowercase() == low)
        .or_else(|| {
            options
                .iter()
                .position(|option| option.to_lowercase().contains(&low))
        })
}

/// What a click on a library row came to: `Ok(false)` when it was held back, else the answer of
/// `shown`.
///
/// # Errors
///
/// The design was opened and `shown` says what it did not reach.
pub fn click_answer(
    opened: bool,
    shown: impl FnOnce() -> Result<(), String>,
) -> Result<bool, String> {
    if !opened {
        return Ok(false);
    }
    shown().map(|()| true)
}

/// What is on screen after a typical zoning was pressed.
#[derive(Clone, Copy, Debug)]
pub struct ZoningPress<'a> {
    /// The colors are still being matched.
    pub busy: bool,
    /// The entry that was pressed.
    pub wanted: i32,
    /// The entry the stone's pattern came from (-1: none).
    pub shown: i32,
    /// The messages since the press: kind and text.
    pub messages: &'a [(String, String)],
}

impl ZoningPress<'_> {
    /// `None`: no answer yet. `Some(Err(text))`: the app refused, with its sentence.
    #[must_use]
    pub fn answer(&self) -> Option<Result<(), String>> {
        if self.busy {
            return None;
        }
        let refusal = self
            .messages
            .iter()
            .find(|(kind, _)| kind == "warning" || kind == "error");
        if let Some((_, text)) = refusal {
            return Some(Err(text.clone()));
        }
        (self.shown == self.wanted).then_some(Ok(()))
    }
}

/// What is on screen after a click on library row `wanted` while the open design has unsaved
/// changes.
#[derive(Clone, Copy, Debug)]
pub struct HeldRow {
    /// The row that was clicked.
    pub wanted: i32,
    /// The row the library has selected.
    pub selected: i32,
    /// `ViewportModel.view_only_reason`.
    pub view_only_reason: i32,
    /// `ViewportModel.view_owner`.
    pub view_owner: i32,
    /// Whether the row's stone is ready to be drawn.
    pub geometry_ready: bool,
}

impl HeldRow {
    /// Why the picture is not this row's own stone, view-only; `None` when it is.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let Self {
            wanted,
            selected,
            view_only_reason,
            view_owner,
            geometry_ready,
        } = *self;
        if selected == wanted && view_only_reason == 1 && view_owner == 2 && geometry_ready {
            return None;
        }
        Some(format!(
            "library row {wanted} is not held view-only: selected {selected}, view_only_reason \
             {view_only_reason}, view_owner {view_owner}, geometry ready {geometry_ready}"
        ))
    }
}

/// Why `what` did not leave the open design alone; `before` and `after` are its dumps.
#[must_use]
pub fn design_problem(what: &str, before: Option<&str>, after: Option<&str>) -> Option<String> {
    match (before, after) {
        (None, _) => Some(format!(
            "{what}: no design is open, so the check proves nothing"
        )),
        (Some(before), Some(after)) if before == after => None,
        _ => Some(format!("{what} changed the open design")),
    }
}

/// Why a click on design `clicked` did not reach the library, which was asked for `requested`
/// last (-1: nothing).
#[must_use]
pub fn click_problem(clicked: i32, requested: i32) -> Option<String> {
    (clicked != requested).then(|| {
        format!("the click on design {clicked} asked the library for {requested}")
    })
}

/// What a click on an unknown design must leave as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnScreen<'a> {
    /// The design the library has selected (-1: none).
    pub selected: i32,
    /// Whether the editor holds a design.
    pub has_design: bool,
    /// The name of the open design.
    pub design: &'a str,
}

impl OnScreen<'_> {
    /// What of `self` is different in `after`; `None` when nothing is.
    #[must_use]
    pub fn problem_after(&self, after: &OnScreen<'_>) -> Option<String> {
        if self.selected != after.selected {
            Some(format!(
                "the click changed the selection from {} to {}",
                self.selected, after.selected
            ))
        } else if self.has_design != after.has_design {
            Some("the click opened or closed a design".to_owned())
        } else if self.design != after.design {
            Some(format!(
                "the click changed the open design from {:?} to {:?}",
                self.design, after.design
            ))
        } else {
            None
        }
    }
}

/// Why the Color popup does not offer an old single color: `index` is its place in the list
/// (below 0: none), `note` the sentence under the list.
#[must_use]
pub const fn legacy_problem(index: i32, note: &str) -> Option<&'static str> {
    if index < 0 {
        Some("the popup lists no old single color")
    } else if note.is_empty() {
        Some("the popup does not say that the old color is a single one")
    } else {
        None
    }
}

/// Why the picture does not trace the refractive index `wanted`; `traced` is what it traces.
#[must_use]
pub fn traced_index_problem(wanted: f64, traced: Option<f64>) -> Option<String> {
    let Some(traced) = traced else {
        return Some("the picture traces no material".to_owned());
    };
    // Asked as "near enough", so that a NaN is a problem too.
    if (traced - wanted).abs() <= 0.005 {
        None
    } else {
        Some(format!(
            "the picture traces the refractive index {traced:.3}, not {wanted:.3}"
        ))
    }
}

/// The millimeter measure the model holds, and whether a text on screen reads exactly so.
#[derive(Clone, Copy, Debug)]
pub struct MeasureSeen<'a> {
    /// The measure in the model.
    pub text: &'a str,
    /// Whether a text on screen reads exactly `text`.
    pub on_screen: bool,
}

impl MeasureSeen<'_> {
    /// Why this is wrong when the measure must be shown (`wanted`), or must be hidden.
    #[must_use]
    pub fn problem(&self, wanted: bool) -> Option<String> {
        if self.text.is_empty() {
            return Some("the app has no measure, so nothing can be checked".to_owned());
        }
        match (wanted, self.on_screen) {
            (true, false) => Some(format!("the measure {:?} is not on screen", self.text)),
            (false, true) => Some(format!("the stale measure {:?} is on screen", self.text)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
