//! What a figures card says beside its rows: the head's part of Extinction, the block
//! "Where the light goes" and the rows its popover shows for comparison.
//!
//! Every front end builds its words here and only draws them.

use pleochroma::color::metrics::{
    ActiveEnergy, FaceAppearance, HEAD_LADDER_DEG, HeadLadder, LightBudget,
};

use super::{ComparisonFigures, comparison_notes};

/// The six shares of a budget as the legend names them, in the order of the bar.
pub const LIGHT_SHARE_NAMES: [&str; 6] = [
    "Brilliance",
    "Glare",
    "Head shadow",
    "Leak",
    "Dark sky",
    "Unresolved",
];

/// How many of [`LIGHT_SHARE_NAMES`] the legend names whatever their share is, from the first.
const ALWAYS_NAMED: u8 = 4;

/// The two halves of the five labels of "Brilliance by distance", in the order of
/// [`HEAD_LADDER_DEG`].
const LADDER_WORDS: [(&str, &str); 5] = [
    ("No", "head"),
    ("10\u{b0} \u{b7}", "50 cm"),
    ("16\u{b0} \u{b7}", "30 cm"),
    ("23\u{b0} \u{b7}", "20 cm"),
    ("30\u{b0} \u{b7}", "15 cm"),
];

/// One legend cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LightKey {
    /// The place of the share in [`LIGHT_SHARE_NAMES`].
    pub share: u8,
    /// Its name.
    pub name: &'static str,
    /// The share with one decimal, without the percent sign.
    pub value: String,
}

/// One cell of "Brilliance by distance".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LadderCell {
    /// The first half of the label ("16\u{b0} \u{b7}").
    pub top: &'static str,
    /// The second half ("30 cm").
    pub bottom: &'static str,
    /// Brilliance at this angle with one decimal, without the percent sign.
    pub value: String,
    /// The card's figures are scored with exactly this head angle.
    pub marked: bool,
}

/// What the block shows above the ladder.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum LightView {
    /// Nothing was measured: no block.
    #[default]
    Unavailable,
    /// A light that splits into shares.
    Budget {
        /// The six raw shares in percent, which fill the bar.
        shares: [f32; 6],
        /// The legend: Brilliance, Glare, Head shadow and Leak always, Dark sky and Unresolved
        /// from a share that rounds to 0.1.
        keys: Vec<LightKey>,
    },
    /// A measured light without a budget: the line of its three figures.
    Line(String),
}

/// The block "Where the light goes".
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LightBlock {
    /// The bar or the line.
    pub view: LightView,
    /// The five cells of the ladder; empty where there is none.
    pub ladder: Vec<LadderCell>,
}

/// What a card says of one view beside its rows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FigureReadout {
    /// The second sentence of the Extinction tooltip; empty while the share is not known.
    pub extinction_note: String,
    /// The block "Where the light goes".
    pub light: LightBlock,
    /// The rows of the popover's block "For comparison", each its text and its tooltip.
    pub comparison: Vec<(String, String)>,
    /// The line "Light: ..." of the card's copied text; empty where no light was measured.
    pub copy_light_line: String,
}

/// The measured values of one view that a card says beside its rows.
#[derive(Debug, Clone, Copy, Default)]
pub struct MeasuredView<'a> {
    /// Brilliance, Glare and Brightness.
    pub active: Option<&'a ActiveEnergy>,
    /// Where all the light goes.
    pub budget: Option<&'a LightBudget>,
    /// The lit, window and extinct shares of the face.
    pub appearance: Option<&'a FaceAppearance>,
    /// Brilliance by head angle and the comparison skies.
    pub ladder: Option<&'a HeadLadder>,
    /// The head shadow the figures were scored with, `None` where they have none. Only a
    /// rung of the ladder that equals it is marked.
    pub head_deg: Option<f32>,
    /// The share of the light that Fire could not judge, in percent.
    pub fire_unpaired_pct: Option<f32>,
    /// The mean color spread of the returned light, in degrees.
    pub fire_spread_deg: Option<f32>,
    /// The rock difference, 0 to 100.
    pub rock_difference: Option<f32>,
}

/// The readout of the figures of one view.
#[must_use]
pub fn figure_readout(measured: &MeasuredView<'_>) -> FigureReadout {
    let view = measured.budget.map_or_else(
        || {
            measured.active.map_or(LightView::Unavailable, |active| {
                LightView::Line(line(active))
            })
        },
        budget_view,
    );
    // Without measured light nothing of the ladder or the comparison rows is shown.
    let lit = view != LightView::Unavailable;
    let ladder = measured.ladder.filter(|_| lit);
    let comparison = if lit {
        comparison_notes(&ComparisonFigures {
            other_skies: ladder.map(|ladder| ladder.sky_brightness),
            rock_difference: measured.rock_difference,
            fire_unpaired_pct: measured.fire_unpaired_pct,
            fire_spread_deg: measured.fire_spread_deg,
        })
    } else {
        Vec::new()
    };
    let ladder = ladder.map_or_else(Vec::new, |ladder| cells(ladder, measured.head_deg));
    let copy_light_line = measured
        .budget
        .map(super::light_budget_line)
        .or_else(|| measured.active.map(super::light_active_line))
        .unwrap_or_default();
    FigureReadout {
        extinction_note: super::extinction_head_sentence(measured.appearance),
        light: LightBlock { view, ladder },
        comparison,
        copy_light_line,
    }
}

fn budget_view(budget: &LightBudget) -> LightView {
    let shares = [
        budget.brilliance_pct,
        budget.glare_pct,
        budget.head_shadow_pct,
        budget.leak_pct,
        budget.dark_sky_pct,
        budget.unresolved_pct,
    ];
    let keys = (0_u8..)
        .zip(LIGHT_SHARE_NAMES)
        .zip(shares)
        .filter_map(|((share, name), value)| {
            let value = format!("{:.1}", value.max(0.0));
            (share < ALWAYS_NAMED || value != "0.0").then_some(LightKey { share, name, value })
        })
        .collect();
    LightView::Budget { shares, keys }
}

fn line(active: &ActiveEnergy) -> String {
    format!(
        "Brilliance {:.1} % + Glare {:.1} % = Brightness {:.1} %",
        active.brilliance_pct, active.glare_pct, active.brightness_pct
    )
}

fn cells(ladder: &HeadLadder, head_deg: Option<f32>) -> Vec<LadderCell> {
    // A head that is switched off is the rung "No head".
    let scored = head_deg.unwrap_or(0.0).to_bits();
    LADDER_WORDS
        .iter()
        .zip(HEAD_LADDER_DEG)
        .zip(ladder.brilliance)
        .map(|((&(top, bottom), rung), brilliance)| LadderCell {
            top,
            bottom,
            value: format!("{brilliance:.1}"),
            marked: rung.to_bits() == scored,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn budget(shares: [f32; 6]) -> LightBudget {
        LightBudget {
            brilliance_pct: shares[0],
            glare_pct: shares[1],
            head_shadow_pct: shares[2],
            leak_pct: shares[3],
            dark_sky_pct: shares[4],
            unresolved_pct: shares[5],
            samples: 1,
        }
    }

    const fn active(brilliance_pct: f32, glare_pct: f32, brightness_pct: f32) -> ActiveEnergy {
        ActiveEnergy {
            brilliance_pct,
            glare_pct,
            brightness_pct,
            head_shadow_pct: 0.0,
            unresolved_pct: 0.0,
            samples: 1,
            unresolved_bounds_error: false,
        }
    }

    const LADDER: HeadLadder = HeadLadder {
        brilliance: [50.0, 47.5, 44.0, 40.2, 33.0],
        glare: [4.0; 5],
        sky_brightness: [0.0; 3],
    };

    fn marks(head_deg: Option<f32>) -> Vec<bool> {
        let shown = figure_readout(&MeasuredView {
            active: Some(&active(1.0, 1.0, 2.0)),
            ladder: Some(&LADDER),
            head_deg,
            ..MeasuredView::default()
        });
        shown.light.ladder.iter().map(|cell| cell.marked).collect()
    }

    /// Fails when the three states share a presentation, a tiny Dark sky or Unresolved gets
    /// a legend cell or loses its width, one of the first four shares loses its cell at zero,
    /// or a rig is given shares.
    #[test]
    fn the_three_states_are_disjoint() {
        let none = figure_readout(&MeasuredView {
            ladder: Some(&LADDER),
            head_deg: Some(16.0),
            fire_unpaired_pct: Some(3.0),
            fire_spread_deg: Some(0.5),
            rock_difference: Some(9.0),
            ..MeasuredView::default()
        });
        assert_eq!(none.light, LightBlock::default());
        // Without measured light no comparison row either.
        assert_eq!(none.comparison, [] as [(String, String); 0]);

        // Shares that add up to 100: 40 + 5 + 20 + 34.9 + 0.04 + 0.06. 0.04 rounds to 0.0 and
        // has no legend cell, 0.06 rounds to 0.1 and has one; the bar takes all six.
        let shares = [40.0, 5.0, 20.0, 34.9, 0.04, 0.06];
        let uniform = figure_readout(&MeasuredView {
            active: Some(&active(40.0, 5.0, 45.0)),
            budget: Some(&budget(shares)),
            ..MeasuredView::default()
        });
        let LightView::Budget { shares: bar, keys } = uniform.light.view else {
            panic!("{:?}", uniform.light.view);
        };
        assert_eq!(bar.map(f32::to_bits), shares.map(f32::to_bits));
        let legend: Vec<(u8, &str, &str)> = keys
            .iter()
            .map(|key| (key.share, key.name, key.value.as_str()))
            .collect();
        assert_eq!(
            legend,
            [
                (0, "Brilliance", "40.0"),
                (1, "Glare", "5.0"),
                (2, "Head shadow", "20.0"),
                (3, "Leak", "34.9"),
                (5, "Unresolved", "0.1"),
            ]
        );
        assert_eq!(uniform.light.ladder.len(), 0);
        // A stone that returns nothing says so: the first four cells stay at zero.
        let dry = figure_readout(&MeasuredView {
            budget: Some(&budget([0.0, 0.0, 10.0, 90.0, 0.0, 0.0])),
            ..MeasuredView::default()
        });
        let LightView::Budget { keys, .. } = dry.light.view else {
            panic!("{:?}", dry.light.view);
        };
        let shown: Vec<(u8, &str)> = keys
            .iter()
            .map(|key| (key.share, key.value.as_str()))
            .collect();
        assert_eq!(shown, [(0, "0.0"), (1, "0.0"), (2, "10.0"), (3, "90.0")]);

        // A rig brighter than white paper: 101.2 + 5.0 = 106.2.
        let rig = figure_readout(&MeasuredView {
            active: Some(&active(101.2, 5.0, 106.2)),
            ..MeasuredView::default()
        });
        assert_eq!(
            rig.light.view,
            LightView::Line("Brilliance 101.2 % + Glare 5.0 % = Brightness 106.2 %".to_owned())
        );
    }

    /// Fails when a rung is marked without the figures' head equaling it.
    #[test]
    fn only_the_scored_rung_is_marked() {
        assert_eq!(marks(Some(16.0)), [false, false, true, false, false]);
        assert_eq!(marks(Some(13.0)), [false; 5]);
        assert_eq!(marks(Some(16.000_002)), [false; 5]);
        assert_eq!(marks(None), [true, false, false, false, false]);
        let shown = figure_readout(&MeasuredView {
            active: Some(&active(1.0, 1.0, 2.0)),
            ladder: Some(&LADDER),
            head_deg: Some(30.0),
            ..MeasuredView::default()
        });
        let labels: Vec<String> = shown
            .light
            .ladder
            .iter()
            .map(|cell| format!("{} {} {}", cell.top, cell.bottom, cell.value))
            .collect();
        assert_eq!(
            labels,
            [
                "No head 50.0",
                "10\u{b0} \u{b7} 50 cm 47.5",
                "16\u{b0} \u{b7} 30 cm 44.0",
                "23\u{b0} \u{b7} 20 cm 40.2",
                "30\u{b0} \u{b7} 15 cm 33.0",
            ]
        );
    }

    /// Fails when the sentence takes the head shadow of the budget, writes a figure for an
    /// unknown share or drops a measured zero.
    #[test]
    fn the_extinction_note_takes_the_face_share_of_the_head() {
        let face = |extinct_by_head_pct| FaceAppearance {
            lit_pct: 60.0,
            window_pct: 10.0,
            extinct_pct: 30.0,
            extinct_by_head_pct,
        };
        let withheld = budget([40.0, 5.0, 23.0, 30.0, 2.0, 0.0]);
        let note = |appearance: Option<&FaceAppearance>| {
            figure_readout(&MeasuredView {
                budget: Some(&withheld),
                appearance,
                ..MeasuredView::default()
            })
            .extinction_note
        };
        assert_eq!(
            note(Some(&face(7.0))),
            "7 % of the face shows your own shadow."
        );
        assert_eq!(
            note(Some(&face(0.0))),
            "0 % of the face shows your own shadow."
        );
        assert_eq!(note(None), "");
    }
}
