//! What the measurement popover takes from the card that opened it beside the caption and the
//! light budget: the sentence about white paper and the rows of the block "For comparison".
//!
//! None of these values feeds a score. Every front end builds its words here and only draws
//! them.

use super::GRADING_TRAY;

/// The sentence the popover adds for a light that is not the Grading tray.
const OTHER_LIGHT_SENTENCE: &str =
    "In this light 100 % is a sheet of white paper lying where the tray is.";

/// The tooltip of the row "Other skies".
const OTHER_SKIES_TIP: &str = "Brilliance plus Glare at this pose under three model skies, with \
     a hard-edged head of 10\u{b0}. For comparing with figures from elsewhere.";

/// The tooltip of the row "Rock difference".
const ROCK_DIFFERENCE_TIP: &str = "How differently the face looks between two views 6\u{b0} \
     apart. Higher looks more glittering.";

/// The tooltip of the row "Fire not judged".
const FIRE_NOT_JUDGED_TIP: &str =
    "Light whose colors leave through different facets; the Fire figure leaves it out.";

/// The tooltip of the row "Mean color spread".
const COLOR_SPREAD_TIP: &str =
    "The mean angle between the blue and the red of the light that comes back.";

/// The popover's sentence about white paper for figures scored under `label`.
///
/// `label` is what the card's caption calls the lighting. Empty for [`GRADING_TRAY`], which is
/// also what the Contrast view's figures are scored under.
#[must_use]
pub fn popover_light_sentence(label: &str) -> &'static str {
    if label == GRADING_TRAY {
        ""
    } else {
        OTHER_LIGHT_SENTENCE
    }
}

/// The values of one result that are shown for comparison only.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ComparisonFigures {
    /// Brilliance plus Glare under the even, the fading and the brightest-at-45-degrees sky.
    pub other_skies: Option<[f32; 3]>,
    /// The mean difference in lightness between opposite views of the rock, 0 to 100.
    pub rock_difference: Option<f32>,
    /// The share of the light on the face that Fire could not judge, in percent.
    pub fire_unpaired_pct: Option<f32>,
    /// The mean spread between the blue and the red of the returned light, in degrees.
    pub fire_spread_deg: Option<f32>,
}

/// The rows of "For comparison", each its text and its tooltip: one for every value that is
/// there.
#[must_use]
pub fn comparison_notes(figures: &ComparisonFigures) -> Vec<(String, String)> {
    let other_skies = figures.other_skies.map(|[even, fading, mid]| {
        (
            format!(
                "Other skies: even {even:.0} % \u{b7} fading {fading:.0} % \u{b7} brightest at \
                 45\u{b0} {mid:.0} %"
            ),
            OTHER_SKIES_TIP.to_owned(),
        )
    });
    let rock_difference = figures.rock_difference.map(|difference| {
        (
            format!("Rock difference {difference:.0}"),
            ROCK_DIFFERENCE_TIP.to_owned(),
        )
    });
    let not_judged = figures.fire_unpaired_pct.map(|share| {
        (
            format!("Fire not judged {share:.0} %"),
            FIRE_NOT_JUDGED_TIP.to_owned(),
        )
    });
    // The spread of a stone is about a degree, so whole degrees would hide it.
    let spread = figures.fire_spread_deg.map(|degrees| {
        (
            format!("Mean color spread {degrees:.2}\u{b0}"),
            COLOR_SPREAD_TIP.to_owned(),
        )
    });
    [other_skies, rock_difference, not_judged, spread]
        .into_iter()
        .flatten()
        .collect()
}
