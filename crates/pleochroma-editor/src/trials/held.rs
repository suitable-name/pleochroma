//! What a trial is made of when it is recorded: a [`HeldTrial`] is a trial before it has a
//! number, built from the design at the moment the cutter's change lands (so a hook that
//! records after something else changed the design still describes the design it meant).
//!
//! What the Baseline strip knows about the design ([`StripState`]) and how a design is keyed
//! are passed in by the caller ([`hold_now`], [`hold_other`]): only the front end knows the
//! library facts of a custom material (its stored default Crystal Axis and, with a material
//! library, its optics stamp).

use super::TrialOrigin;
use crate::sweep::RowMetrics;
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;

/// A trial that has no number yet: the design, its masts and figures when they were known, the
/// material the figures were scored in, and where it came from.
#[derive(Debug, Clone)]
pub struct HeldTrial {
    /// The design to keep.
    pub design: Design,
    /// Its solved masts, when it had a solve.
    pub solved: Option<Vec<SolvedTier>>,
    /// The figures, when the Baseline strip has scored this design already.
    pub metrics: Option<RowMetrics>,
    /// The key the figures are filed under (see [`super::keys`]).
    pub key: String,
    /// The epoch of the design the trial belongs to.
    pub epoch: u64,
    /// The design generation whose figures the strip will deliver, when they are not in yet.
    pub awaiting: Option<u64>,
    /// The strip has scored this generation already and it gives no stone: nothing to re-score.
    pub scored_no_stone: bool,
    /// Where the trial came from.
    pub origin: TrialOrigin,
    /// The label; `None` takes the tier diff from the trial before ([`super::TrialBook::push`]).
    pub label: Option<String>,
}

/// What the Baseline strip knows about the design at one generation.
///
/// `figures` is the strip's scored figures with the key they were scored under (`None` while
/// the strip has not scored that generation); `solved` are the masts the last solve produced
/// for it.
#[derive(Debug, Clone, Default)]
pub struct StripState {
    /// The strip's key and score for the generation; `None` while it has not scored it.
    pub figures: Option<(String, Option<RowMetrics>)>,
    /// The masts the last solve produced for the generation.
    pub solved: Option<Vec<SolvedTier>>,
}

/// The design now, as a trial of `origin`, belonging to the design opened at `epoch`.
///
/// With the strip's figures for `generation` in `strip` the trial carries them and their key;
/// without them its figures are filled in when they arrive for that generation. `key_of` is the
/// front end's trial key of a design (see [`super::keys`]). `label` replaces the automatic
/// tier diff.
#[must_use]
pub fn hold_now(
    design: &Design,
    epoch: u64,
    generation: u64,
    strip: StripState,
    key_of: &dyn Fn(&Design) -> String,
    origin: TrialOrigin,
    label: Option<String>,
) -> HeldTrial {
    // The strip's figures carry the key they were scored under (the material's stored default
    // axis and optics included); without them the key is made from the design now.
    let (key, metrics, awaiting) = match strip.figures {
        Some((key, metrics)) => (key, metrics, None),
        None => (key_of(design), None, Some(generation)),
    };
    let scored_no_stone = metrics.is_none() && awaiting.is_none();
    HeldTrial {
        design: design.clone(),
        solved: strip.solved,
        metrics,
        scored_no_stone,
        key,
        epoch,
        awaiting,
        origin,
        label,
    }
}

/// Another design of the open document (the one before a Retarget apply) as a trial of
/// `origin`, belonging to the design opened at `epoch`. Its figures are not known: "Re-score
/// Trials" scores them on demand.
#[must_use]
pub fn hold_other(
    design: Design,
    solved: Option<Vec<SolvedTier>>,
    epoch: u64,
    key_of: &dyn Fn(&Design) -> String,
    origin: TrialOrigin,
    label: Option<String>,
) -> HeldTrial {
    HeldTrial {
        key: key_of(&design),
        design,
        solved,
        metrics: None,
        scored_no_stone: false,
        epoch,
        awaiting: None,
        origin,
        label,
    }
}
