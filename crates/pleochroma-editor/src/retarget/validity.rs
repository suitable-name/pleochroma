//! Retarget analysis and manufacturing checks, with a mandatory original-meet gate.
//! Geometry is captured before Shift and retained independently of mutable analyses.

use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{SolidMesh, SolidStatus, StoneProportions},
};
use pleochroma_cut_core::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, Design, ManufacturabilityWarning,
    check_manufacturability,
    design::{
        girdle_band::{corner_resolution, girdle_band_in},
        hinge::{FacetSide, SolidFacets, TierHinge, solid_facets_in, tier_hinges_in},
        is_girdle_angle, is_horizontal_angle, tier_plane_ranges_aligned,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

/// The thinnest girdle a retarget may leave, as a fraction of the original thickness. It
/// applies to the overall girdle figure and, separately, to the band's thinnest point.
pub const MIN_GIRDLE_FRACTION: f64 = 0.5;

/// A thinnest point at or below this many percent of the width is a knife edge: the crown-side
/// and pavilion-side edges of the girdle meet. A backstop only.
///
/// [`analyze`] snaps every corner gap within
/// [`pleochroma_cut_core::design::girdle_band::corner_resolution`] to exactly zero, so a real
/// knife edge reads `0.0` and this figure never decides it.
pub const KNIFE_EDGE_PERCENT: f64 = 1e-4;

/// The headline names the thinnest point only when it differs from the girdle figure by more
/// than this many percentage points: otherwise there is nothing new to say.
const THINNEST_SHOWN_FROM: f64 = 0.05;

/// The narrowest stone width a percentage is read against (the same floor `StoneProportions`
/// uses).
const MIN_WIDTH: f64 = 1e-9;

/// The own facet ring of a flat tier (the table, the culet or any other horizontal plane).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlatRing {
    /// The tier's position in `design.tiers`.
    pub tier_index: usize,
    /// Which side of the girdle the tier faces.
    pub side: FacetSide,
    /// The ring's area, in the design's own mast units squared.
    pub area: f64,
    /// The ring's height (`y`).
    pub height: f64,
}

/// Everything the gate needs to know about one solved stone.
#[derive(Debug, Clone)]
pub struct StoneAnalysis {
    /// Immutable original network, captured before any geometric adjustment.
    pub preservation:
        Option<std::sync::Arc<pleochroma_cut_core::meet_preservation::MeetPreservationBaseline>>,
    /// Authored state that produced this analysis; never reconstructed from summary figures.
    authored: Option<std::sync::Arc<Design>>,
    /// Shared by clones of one original. Candidate analyses allocate no memo.
    pub(super) columns: Option<std::sync::Arc<std::sync::Mutex<super::metrics::OriginalColumns>>>,
    /// The solved masts the figures below come from.
    pub solved: Vec<SolvedTier>,
    /// The stone's planes (`planes_from_solved`), as `(normal, offset)`.
    pub planes: Vec<(DVec3, f64)>,
    /// The closed solid mesh of [`Self::planes`] the figures were measured from, kept so a
    /// caller that needs the live facets (a fix comparing two stones) does not build it again.
    pub mesh: std::sync::Arc<SolidMesh>,
    /// Which planes of `planes` each tier contributes, in tier order.
    pub ranges: Vec<Range<usize>>,
    /// The girdle thickness as a percentage of the stone's width, if there is a girdle.
    pub girdle_percent: Option<f64>,
    /// The girdle band's thinnest point as a percentage of the stone's width: the smallest
    /// vertical gap between its crown-side and pavilion-side edges at any corner, if a girdle
    /// wall is live. Never more than the overall figure in `girdle_percent`, which reads the
    /// highest and the lowest wall vertex.
    pub girdle_thinnest_percent: Option<f64>,
    /// The table width as a percentage of the stone's width, if there is a table.
    pub table_percent: Option<f64>,
    /// The crown height (the top of the solid above the girdle band), in the stone's own
    /// units, if there is a live girdle.
    pub crown_height: Option<f64>,
    /// The pavilion depth (the bottom of the solid below the girdle band), if there is a
    /// live girdle.
    pub pavilion_depth: Option<f64>,
    /// `crown_height / pavilion_depth`: the stone's silhouette. `None` unless both are known
    /// and the depth is a real length.
    pub crown_to_pavilion: Option<f64>,
    /// The total depth (table to culet) as a percentage of the stone's width (H/W).
    pub depth_percent: Option<f64>,
    /// Which facets of which tier reach the solid's surface.
    pub facets: SolidFacets,
    /// The own ring of every flat tier that has one.
    pub flats: Vec<FlatRing>,
    /// The lowest and highest height of the girdle tiers' rings, if any is live.
    pub girdle_band: Option<(f64, f64)>,
    /// Tiers whose facets are already too small to cut.
    pub undersized: BTreeSet<usize>,
    /// The girdle corners (hinge) of every flat crown or pavilion tier (empty unless asked for).
    pub hinges: BTreeMap<usize, TierHinge>,
    /// For every tier that meets a point of the stone cut so far, the three planes forming that
    /// point ([`Design::meet_targets`]), so a retarget can put the tier back through the point
    /// of the same planes after the angles moved (empty unless asked for, like
    /// [`Self::hinges`]: the ORIGINAL stone's).
    pub meet_targets: Vec<pleochroma_cut_core::MeetTarget>,
}

impl StoneAnalysis {
    /// The authored design that produced this analysis.
    #[must_use]
    pub fn authored(&self) -> Option<&Design> {
        self.authored.as_deref()
    }

    /// This stone with its girdle band thickened by `delta` (in the stone's own units): the
    /// crown half is translated up by `delta / 2` and the pavilion half down by `delta / 2`.
    ///
    /// Only what re-anchoring reads is moved: every crown-side hinge point `y += delta / 2`,
    /// every pavilion-side one `y -= delta / 2`, the offset of every tier plane that leans up
    /// or down by `normal.y * shift` (so a hinge still lies on the planes it lay on), the
    /// flat rings' heights and the girdle band's ends. Vertical (girdle) planes, the preform's
    /// planes and the figures measured on the stone (percentages, areas, `solved`) are left
    /// as they were: the plan view, the table and culet area and the crown-to-pavilion ratio
    /// are all translation invariant, and the gate always judges against the UNSPLIT stone.
    #[must_use]
    pub fn split_at_girdle(&self, delta: f64) -> Self {
        let half = 0.5 * delta;
        let shift_of = |side: FacetSide| match side {
            FacetSide::Crown => half,
            FacetSide::Pavilion => -half,
        };
        let mut split = self.clone();
        for hinge in split.hinges.values_mut() {
            hinge.point.y += shift_of(hinge.side);
        }
        for flat in &mut split.flats {
            flat.height += shift_of(flat.side);
        }
        for (tier_index, range) in self.ranges.iter().enumerate() {
            // The tier's own side decides: a tier with a hinge (or a flat ring) moves with
            // that hinge, so a plane leaning just off vertical still lies where the
            // translated hinge does. Only a tier with neither falls back to the lean.
            let tier_side = self
                .hinges
                .get(&tier_index)
                .map(|hinge| hinge.side)
                .or_else(|| {
                    self.flats
                        .iter()
                        .find(|flat| flat.tier_index == tier_index)
                        .map(|flat| flat.side)
                });
            for index in range.clone() {
                if let Some((normal, offset)) = split.planes.get_mut(index) {
                    let shift = if let Some(side) = tier_side {
                        shift_of(side)
                    } else if normal.y > MIN_VERTICAL_NORMAL {
                        half
                    } else if normal.y < -MIN_VERTICAL_NORMAL {
                        -half
                    } else {
                        continue;
                    };
                    *offset = normal.y.mul_add(shift, *offset);
                }
            }
        }
        split.girdle_band = split
            .girdle_band
            .map(|(low, high)| (low - half, high + half));
        split
    }
}

/// A plane whose normal leans less than this from the horizontal is a girdle wall: it does not
/// move when a half of the stone is translated vertically.
const MIN_VERTICAL_NORMAL: f64 = 1e-9;

mod reason;
pub use reason::InvalidReason;

mod strategy;
pub use strategy::RetargetStrategy;

/// The overall verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidityStatus {
    /// The retargeted stone passes every check.
    Valid,
    /// At least one check fails: Apply is disabled.
    Invalid,
    /// The current design itself does not solve, so nothing could be compared. Apply is
    /// disabled too: an unchecked check has no candidate stone and no baseline, so there is
    /// no change that could be applied ([`RetargetValidity::allows_apply`] is `Valid` only).
    Unchecked,
}

/// The girdle and table figures the verdict line quotes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ValidityFigures {
    /// Girdle thickness before, percent of the width.
    pub girdle_was: Option<f64>,
    /// Girdle thickness after.
    pub girdle_now: Option<f64>,
    /// The girdle's thinnest point before, percent of the width.
    pub thinnest_was: Option<f64>,
    /// The girdle's thinnest point after.
    pub thinnest_now: Option<f64>,
    /// Table width before, percent of the width.
    pub table_was: Option<f64>,
    /// Table width after.
    pub table_now: Option<f64>,
    /// Crown height over pavilion depth before: the silhouette.
    pub ratio_was: Option<f64>,
    /// Crown height over pavilion depth after.
    pub ratio_now: Option<f64>,
    /// Total depth before, percent of the width (H/W).
    pub depth_was: Option<f64>,
    /// Total depth after.
    pub depth_now: Option<f64>,
    /// How much the girdle band was thickened to keep its corners, as a percentage of the
    /// original band thickness (the girdle allowance's rung that was used), or `None` when
    /// the girdle keeps its thickness.
    ///
    /// The detail line that quotes it describes the thickening alone, not the whole change:
    /// the angles may have moved the crown-to-pavilion ratio and the flats with them.
    pub girdle_thickened_percent: Option<f64>,
}

/// The gate's result for one retarget candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct RetargetValidity {
    /// The verdict.
    pub status: ValidityStatus,
    /// Why the candidate failed or could not be checked. Empty for a valid candidate.
    pub reasons: Vec<InvalidReason>,
    /// Things worth knowing that do not make the candidate invalid.
    pub warnings: Vec<String>,
    /// How a valid candidate compares with the look of the design it started from
    /// ([`super::look`]); `None` for a candidate that is not valid or has no measurable look.
    /// A look that changed is also a sentence of [`Self::warnings`].
    pub look: Option<pleochroma_cut_core::LookReport>,
    /// The figures behind the verdict line.
    pub figures: ValidityFigures,
    /// The outcome after projection, meet repair and the validity checks.
    pub strategy: RetargetStrategy,
}

/// One headline clause for a figure pair: `girdle 5.9 % (was 5.9 %)` when both are known,
/// `no table (was 56 %)` when only the original had the figure, `table 40 % (had none)` when
/// only the retargeted stone has it, and nothing when neither does.
fn figure_clause(
    name: &str,
    now: Option<f64>,
    was: Option<f64>,
    decimals: usize,
) -> Option<String> {
    match (now, was) {
        (Some(now), Some(was)) => Some(format!(
            "{name} {now:.decimals$} % (was {was:.decimals$} %)"
        )),
        (None, Some(was)) => Some(format!("no {name} (was {was:.decimals$} %)")),
        (Some(now), None) => Some(format!("{name} {now:.decimals$} % (had none)")),
        (None, None) => None,
    }
}

impl RetargetValidity {
    /// Whether the candidate keeps the look of the design it started from: every facet row's
    /// share of its zone and the order of the rows. `None` when the look was not measured.
    #[must_use]
    pub fn keeps_look(&self) -> Option<bool> {
        self.look
            .as_ref()
            .map(pleochroma_cut_core::LookReport::shares_and_order_kept)
    }

    /// A verdict for a design that could not be compared at all.
    #[must_use]
    pub fn unchecked(note: &InvalidReason) -> Self {
        Self {
            status: ValidityStatus::Unchecked,
            reasons: vec![note.clone()],
            warnings: Vec::new(),
            look: None,
            figures: ValidityFigures::default(),
            strategy: RetargetStrategy::Failed,
        }
    }

    /// The verdict for a candidate [`judge`] returned `reasons` for (empty means valid),
    /// with the girdle and table figures read from `original` and the candidate's own
    /// analysis. The proposed strategy records whether a refit or optimization ran.
    /// The verdict describes the differences that survived the check.
    #[must_use]
    pub fn judged(
        original: &StoneAnalysis,
        candidate: &Result<StoneAnalysis, InvalidReason>,
        mut reasons: Vec<InvalidReason>,
        strategy: RetargetStrategy,
    ) -> Self {
        let strategy = if reasons.is_empty() {
            candidate
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|analysis| strategy.delivered(original, analysis))
                .unwrap_or_else(|reason| {
                    reasons.push(reason);
                    RetargetStrategy::Failed
                })
        } else {
            RetargetStrategy::Failed
        };
        let now = candidate.as_ref().ok();
        let girdle_now = now.and_then(|analysis| analysis.girdle_percent);
        let thinnest_now = now.and_then(|analysis| analysis.girdle_thinnest_percent);
        let table_now = now.and_then(|analysis| analysis.table_percent);
        let ratio_now = now.and_then(|analysis| analysis.crown_to_pavilion);
        let depth_now = now.and_then(|analysis| analysis.depth_percent);
        let mut warnings = now.map_or_else(Vec::new, |analysis| warnings_for(original, analysis));
        // The look is read for a stone that may be applied; one the gate refuses has its
        // reasons to show instead.
        let look = now
            .filter(|_| reasons.is_empty())
            .and_then(|analysis| super::look::look_between(original, analysis));
        warnings.extend(
            look.as_ref()
                .and_then(|report| super::look::look_warning_for(report, original)),
        );
        Self {
            status: if reasons.is_empty() {
                ValidityStatus::Valid
            } else {
                ValidityStatus::Invalid
            },
            reasons,
            warnings,
            look,
            figures: ValidityFigures {
                girdle_was: original.girdle_percent,
                girdle_now,
                thinnest_was: original.girdle_thinnest_percent,
                thinnest_now,
                table_was: original.table_percent,
                table_now,
                ratio_was: original.crown_to_pavilion,
                ratio_now,
                depth_was: original.depth_percent,
                depth_now,
                girdle_thickened_percent: None,
            },
            strategy,
        }
    }

    /// This verdict with the girdle allowance's rung recorded: the band was thickened by
    /// `fraction` of its original thickness (`None` or a non-positive value records nothing).
    #[must_use]
    pub fn with_girdle_thickened(mut self, fraction: Option<f64>) -> Self {
        self.figures.girdle_thickened_percent = fraction
            .filter(|fraction| fraction.is_finite() && *fraction > 0.0)
            .map(|fraction| 100.0 * fraction);
        self
    }

    /// This verdict with whether every tier that met a point of the original still meets one
    /// on the stone cut so far ([`super::keep_meets::meets_kept_in`]): a valid verdict of a
    /// stone that lost a meet carries [`super::keep_meets::MEETS_NOT_KEPT`] as a warning.
    #[must_use]
    pub fn with_meets_kept(mut self, kept: bool) -> Self {
        if !kept && self.status == ValidityStatus::Valid {
            self.warnings
                .push(super::keep_meets::MEETS_NOT_KEPT.to_string());
        }
        self
    }

    /// `true` when Apply may go ahead: only a valid verdict. An invalid one fails a check, and
    /// an unchecked one has no candidate stone to apply.
    #[must_use]
    pub fn allows_apply(&self) -> bool {
        self.status == ValidityStatus::Valid
    }

    /// The thinnest-point clause of the headline, `thinnest point 0.40 % (was 0.25 %)`, or
    /// nothing when the figures are missing or the thinnest point is no different from the
    /// girdle figure the headline already quotes.
    fn thinnest_clause(&self) -> Option<String> {
        let figures = &self.figures;
        let (Some(now), Some(was)) = (figures.thinnest_now, figures.thinnest_was) else {
            return None;
        };
        let adds_nothing = figures
            .girdle_now
            .is_some_and(|girdle| (girdle - now).abs() <= THINNEST_SHOWN_FROM);
        (!adds_nothing).then(|| format!("thinnest point {now:.2} % (was {was:.2} %)"))
    }

    /// The depth clause of the headline, `depth 61 % (was 58 %)`, or nothing when either
    /// depth figure is missing.
    fn depth_clause(&self) -> Option<String> {
        match (self.figures.depth_now, self.figures.depth_was) {
            (Some(now), Some(was)) => Some(format!("depth {now:.0} % (was {was:.0} %)")),
            _ => None,
        }
    }

    /// The one-line verdict, e.g. `Valid: girdle 2.1 % (was 2.3 %), table 56 % (was 56 %),
    /// depth 61 % (was 58 %)` or `Not valid: The girdle disappears.`
    ///
    /// A valid verdict also names the girdle's thinnest point, `girdle 5.9 % (was 5.9 %),
    /// thinnest point 0.40 % (was 0.25 %), table ...`, when that differs from the girdle
    /// figure: the overall figure cannot show a thin corner. The depth clause closes the
    /// line when both depth figures are known, so the cutter sees the silhouette change.
    ///
    /// The valid headline is built from the clauses whose figures exist. The girdle and table
    /// clauses name a figure missing on one side in words: `no table (was 56 %)` when the
    /// retargeted stone has none, `table 40 % (had none)` when only the original had one. A
    /// figure missing on both sides drops its clause, as do a missing thinnest point or depth;
    /// a verdict with no clause at all is just `Valid`.
    #[must_use]
    pub fn headline(&self) -> String {
        match self.status {
            ValidityStatus::Valid => {
                let figures = &self.figures;
                let clauses: Vec<String> = [
                    figure_clause("girdle", figures.girdle_now, figures.girdle_was, 1),
                    self.thinnest_clause(),
                    figure_clause("table", figures.table_now, figures.table_was, 0),
                    self.depth_clause(),
                ]
                .into_iter()
                .flatten()
                .collect();
                if clauses.is_empty() {
                    "Valid".to_string()
                } else {
                    format!("Valid: {}", clauses.join(", "))
                }
            }
            ValidityStatus::Invalid => {
                let first = self
                    .reasons
                    .first()
                    .map_or_else(String::new, InvalidReason::message);
                format!("Not valid: {first}")
            }
            ValidityStatus::Unchecked => {
                let why = self
                    .reasons
                    .first()
                    .map_or_else(String::new, |reason| reason.message_for(Subject::Current));
                format!("Could not check this change. The current design has a problem: {why}")
            }
        }
    }

    /// The reasons after the first, one sentence each (the headline already quotes the
    /// first), then the crown-to-pavilion ratio line when both ratios are known, then the
    /// warnings.
    ///
    /// A valid verdict whose girdle band was thickened adds a line about the thickening
    /// alone: the thickening by itself leaves the plan view, the table and culet size and the
    /// crown-to-pavilion ratio as they were. The line says nothing about the rest of the
    /// change, which may have moved the ratio and the flats.
    #[must_use]
    pub fn detail_lines(&self) -> Vec<String> {
        let skip = usize::from(self.status == ValidityStatus::Invalid);
        let mut lines: Vec<String> = if self.status == ValidityStatus::Unchecked {
            Vec::new()
        } else {
            self.reasons
                .iter()
                .skip(skip)
                .map(InvalidReason::message)
                .collect()
        };
        if self.status != ValidityStatus::Unchecked
            && let (Some(now), Some(was)) = (self.figures.ratio_now, self.figures.ratio_was)
        {
            lines.push(format!("Crown-to-pavilion ratio {now:.2} (was {was:.2})."));
        }
        if self.status == ValidityStatus::Valid
            && let Some(percent) = self.figures.girdle_thickened_percent
        {
            lines.push(format!(
                "The girdle was thickened by {percent:.0} % so its corners keep their thickness; the thickening by itself leaves the plan view, the table and culet size and the crown-to-pavilion ratio as they were."
            ));
        }
        lines.extend(self.warnings.iter().cloned());
        lines
    }
}

mod geometry;
pub use geometry::polygon_area;
use geometry::{mean_height, rings_by_plane};

mod analysis;
pub(in crate::retarget) use analysis::analyze_solved_controlled;
pub use analysis::{AnalysisStop, analyze, analyze_controlled};
#[cfg(test)]
pub(in crate::retarget) use analysis::{preparations, solve_runs};

mod message;
pub use message::Subject;

/// Whether a girdle whose thinnest point was `was_percent` of the width and is now `now_percent`
/// has thinned out at its corners: it runs to a knife edge, or it is under
/// [`MIN_GIRDLE_FRACTION`] of what it was. A girdle that was a knife edge already has nothing to
/// lose.
fn thins_out_at_corners(was_percent: f64, now_percent: f64) -> bool {
    was_percent > KNIFE_EDGE_PERCENT
        && (now_percent <= KNIFE_EDGE_PERCENT || now_percent < MIN_GIRDLE_FRACTION * was_percent)
}

/// Compares a candidate with the original and returns every reason it is not acceptable,
/// with the preservation facts of the validation it made.
///
/// The facts are `None` when it could not validate: no original network, no authored
/// candidate, a candidate that did not analyse, or a validation that refused the candidate.
/// `design` is the original design (for tier names; a retarget never adds or removes
/// tiers, so the candidate's tier positions are the same). An empty reason list means valid.
#[must_use]
pub fn judge_with_facts(
    design: &Design,
    original: &StoneAnalysis,
    candidate: &Result<StoneAnalysis, InvalidReason>,
) -> (
    Vec<InvalidReason>,
    Option<pleochroma_cut_core::meet_preservation::PreservationFacts>,
) {
    let candidate = match candidate {
        Ok(analysis) => analysis,
        Err(reason) => return (vec![reason.clone()], None),
    };
    let mut reasons = Vec::new();
    let mut facts = None;
    match (&original.preservation, &candidate.authored) {
        (Some(baseline), Some(authored)) => {
            if let Err(error) = crate::session::check_delivered_relations(authored) {
                reasons.push(InvalidReason::RelationFails(
                    crate::edit_error_text::materialize_error_text(authored, &error),
                ));
            }
            match baseline.validate(
                authored,
                pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
            ) {
                Ok(validated) => facts = Some(validated),
                Err(error) => reasons.push(InvalidReason::Preservation(error)),
            }
        }
        (None, _) => reasons.push(InvalidReason::MissingBaseline),
        (Some(_), None) => reasons.push(InvalidReason::MissingValidation),
    }
    reasons.extend(stone_reasons(design, original, candidate));
    (reasons, facts)
}

/// Compares a candidate with the original and returns every reason it is not acceptable.
///
/// [`judge_with_facts`] without the preservation facts: `design` is the original design (for
/// tier names; a retarget never adds or removes tiers, so the candidate's tier positions are
/// the same). An empty result means valid.
#[must_use]
pub fn judge(
    design: &Design,
    original: &StoneAnalysis,
    candidate: &Result<StoneAnalysis, InvalidReason>,
) -> Vec<InvalidReason> {
    judge_with_facts(design, original, candidate).0
}

/// [`judge`] without the meet-preservation check: every reason the finished STONE is not
/// acceptable (girdle, flats, lost or partly lost tiers, undersized facets).
///
/// For a change that is not a retarget and cannot keep the original meet network by its
/// nature, such as the verdict's "Add a table", which cuts the crown's apex away and adds a
/// facet. Those fixes judge the stone alone; a retarget or an optimizer result must go
/// through [`judge`].
#[must_use]
pub fn judge_stone(
    design: &Design,
    original: &StoneAnalysis,
    candidate: &Result<StoneAnalysis, InvalidReason>,
) -> Vec<InvalidReason> {
    match candidate {
        Ok(analysis) => stone_reasons(design, original, analysis),
        Err(reason) => vec![reason.clone()],
    }
}

/// How deep a flat's ring lies inside the girdle band, in the stone's own units: positive
/// inside, negative outside. A crown-side flat (a table) is measured down from the band's
/// top; a pavilion-side one (a culet) is measured up from its bottom.
fn depth_inside_band(flat: &FlatRing, band: (f64, f64)) -> f64 {
    let (low, high) = band;
    match flat.side {
        FacetSide::Crown => high - flat.height,
        FacetSide::Pavilion => flat.height - low,
    }
}

/// The stone checks of [`judge_stone`] for a candidate that did analyse.
fn stone_reasons(
    design: &Design,
    original: &StoneAnalysis,
    candidate: &StoneAnalysis,
) -> Vec<InvalidReason> {
    let name_of = |index: usize| {
        design
            .tiers
            .get(index)
            .map_or_else(String::new, |tier| tier.name.clone())
    };
    let mut reasons = Vec::new();

    if let Some(was) = original.girdle_percent {
        match candidate.girdle_percent {
            None => reasons.push(InvalidReason::GirdleGone),
            Some(now) if now < MIN_GIRDLE_FRACTION * was => {
                reasons.push(InvalidReason::GirdleTooThin {
                    was_percent: was,
                    now_percent: now,
                });
            }
            Some(_) => {}
        }
    }

    if let (Some(was), Some(now)) = (
        original.girdle_thinnest_percent,
        candidate.girdle_thinnest_percent,
    ) && thins_out_at_corners(was, now)
    {
        reasons.push(InvalidReason::GirdleThinAtCorners {
            was_percent: was,
            now_percent: now,
        });
    }

    if let Some(band) = candidate.girdle_band {
        let tolerance = corner_resolution(&candidate.planes);
        for was in &original.flats {
            let Some(now) = candidate
                .flats
                .iter()
                .find(|other| other.tier_index == was.tier_index)
            else {
                continue;
            };
            let inside_now = depth_inside_band(now, band);
            let inside_was = original
                .girdle_band
                .map_or(f64::NEG_INFINITY, |band| depth_inside_band(was, band));
            if inside_now > tolerance && inside_now > inside_was + tolerance {
                reasons.push(InvalidReason::FlatOffGirdle {
                    tier_index: now.tier_index,
                    tier_id: design.tier_ids.get(now.tier_index).copied(),
                    side: now.side,
                });
            }
        }
    }

    let mut reported = BTreeSet::new();
    for (index, (was, now)) in original
        .facets
        .tiers
        .iter()
        .zip(&candidate.facets.tiers)
        .enumerate()
    {
        if was.alive > 0 && now.alive == 0 {
            reported.insert(index);
            reasons.push(InvalidReason::TierLost {
                tier_index: index,
                tier_id: design.tier_ids.get(index).copied(),
                name: name_of(index),
            });
        } else if now.alive < was.alive {
            reported.insert(index);
            reasons.push(InvalidReason::TierPartlyLost {
                tier_index: index,
                tier_id: design.tier_ids.get(index).copied(),
                name: name_of(index),
                lost: was.alive - now.alive,
                total: was.total,
            });
        }
    }

    for &index in &candidate.undersized {
        if !original.undersized.contains(&index) && !reported.contains(&index) {
            reasons.push(InvalidReason::FacetsTooSmall {
                tier_index: index,
                tier_id: design.tier_ids.get(index).copied(),
                name: name_of(index),
            });
        }
    }
    reasons
}

/// Notes that do not make a candidate invalid.
#[must_use]
pub fn warnings_for(original: &StoneAnalysis, candidate: &StoneAnalysis) -> Vec<String> {
    let mut warnings = Vec::new();
    if candidate.facets.preform_alive > original.facets.preform_alive {
        warnings.push(
            "The retargeted stone touches the rough in places it did not before.".to_string(),
        );
    }
    warnings
}

#[cfg(test)]
mod tests;
