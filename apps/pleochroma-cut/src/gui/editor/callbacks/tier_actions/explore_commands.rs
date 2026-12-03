//! The four manual Design Paths commands: Add Culet Facets, Add Break Facets, Split Tier and
//! Merge with.
//!
//! Each command is one builder of `pleochroma_cut_core::explore::moves` followed by the whole gate
//! (`check_stone`), so a manual command refuses exactly where the search would drop the candidate. The
//! popover (`ui/components/tier_builder_popover.slint`) only offers what the builders can emit: the
//! index sets come from `index_candidates` and `split_index_sets`, the corners under "Meet At" from
//! building once per corner rank, the merge partners from the tiers `merge::build` accepts.
//!
//! # Threads
//!
//! Reading the stone, building and gating are solves, so none of them runs on the UI thread. A
//! request bumps [`SERIAL`] and starts a worker; the worker's result comes back through
//! `upgrade_in_event_loop` and is dropped when a newer request has superseded it. The base analysis
//! of the open design is kept per design generation ([`BASE_CACHE`]), so a second command on the
//! same design does not read the stone again. The ghost on the stone is drawn by the existing ghost
//! worker (`submit_design_ghost_preview`).
//!
//! # The window's state
//!
//! The inputs live in `EditorModel`'s `builder_*` properties. [`Session`] holds what the window was
//! opened for and the stone of the inputs last built. "Add" applies that stone as one undo step
//! (`replacement_edit`, `try_apply_mapped`); when the inputs changed after the last build, the click
//! waits for the new build and applies it if it can be cut.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use pleochroma::{geometry::meet_solver::Block, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    Design,
    design::{is_girdle_angle, is_horizontal_angle},
    explore::{
        BaseAnalysis, BuildRefusal, GateFailure, GateFailureKind, GateRules, MoveFamily, Seed,
        check_stone, index_candidates,
        moves::{
            break_facets::{self, BREAK_ANGLE_STEPS_DEG, BreakParams},
            culet::{self, CULET_ANGLE_STEPS_DEG, CuletParams},
            merge::{self, MERGE_MAX_ANGLE_GAP_DEG, MergeParams},
            split::{self, SplitParams, split_index_sets},
        },
    },
    optics_hints::SAFE_MARGIN_DEG,
};
use pleochroma_editor::{
    explore_view::text::refusal_sentence,
    material_lookup::{EditorMaterialLookup, resolved_gem_material_for_design},
    slider_ranges::format_angle_text,
    variants::replacement_edit,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::history::{HistoryMove, refresh_after_renumbering_move};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            state::EditorState,
            view::{SolidLastSolved, submit_design_ghost_preview, submit_preview_replan},
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// The most corners listed under "Meet At".
const MEET_CHOICES: usize = 5;

/// The most merge partners listed.
const PARTNER_CHOICES: usize = 6;

/// How many teeth of an index set the "Index Set" list prints before it cuts the line.
const SET_LABEL_TEETH: usize = 6;

/// A typed angle must stay below this many degrees; 90 is a girdle, not a facet.
const MAX_TYPED_ANGLE_DEG: f64 = 90.0;

/// The break angle offered first when the design has no main tier to start from, in degrees.
const FALLBACK_BREAK_ANGLE_DEG: f64 = 40.0;

/// The break angle offered first is kept below this, in degrees.
const MAX_DEFAULT_BREAK_ANGLE_DEG: f64 = 89.0;

/// An angle change smaller than this, in degrees, is no change: a split keeps the angle bit for bit.
const ZERO_OFFSET_DEG: f64 = 5e-9;

/// Two teeth closer than this are the same tooth.
const SAME_TOOTH: f64 = 1e-6;

/// The window is not open.
const STATUS_IDLE: i32 = 0;
/// The stone is being read; the first stone is not known yet.
const STATUS_OPENING: i32 = 1;
/// The stone of the inputs can be cut; its ghost shows.
const STATUS_READY: i32 = 2;
/// The inputs cannot be cut; the reason is shown.
const STATUS_REFUSED: i32 = 3;
/// New inputs are being worked out.
const STATUS_UPDATING: i32 = 4;

/// "Meet At" when the stone has no corner for the new facets.
const NO_CORNER_PLACEHOLDER: &str = "No corner on the stone as cut";
/// "Meet At" when there is no stone to list corners of.
const NO_MEET_PLACEHOLDER: &str = "No meet point to show";
/// Said under the angle field for text that is not an angle.
const ANGLE_NOT_A_NUMBER: &str =
    "Type the angle as a plain number, in degrees, above 0\u{b0} and below 90\u{b0}.";
/// Said when the stone cannot be read at all.
const UNREADABLE_TEXT: &str = "The design does not solve yet, so the stone cannot be read.";
/// Said when the design was edited while a window of a command was open.
const STALE_TEXT: &str = "The design changed while this window was open. Open it again.";
/// Said when the editor state is borrowed by something else.
const BUSY_TEXT: &str = "The editor is busy. Try again in a moment.";
/// Said by a command of the palette that needs a tier when none is selected.
const NO_TIER_TEXT: &str = "Select a tier in the tier table first.";

/// Bumped by every request and every close; a result whose serial differs is dropped.
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// Bumped by every merge probe; a probe result whose serial differs is dropped.
static PROBE_SERIAL: AtomicU64 = AtomicU64::new(0);

/// The four commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    /// "Add Culet Facets...": new facets near the culet.
    Culet,
    /// "Add Break Facets...": a new tier between the girdle and the mains.
    Break,
    /// "Split Tier...": one pavilion tier becomes two.
    Split,
    /// "Merge with...": two tiers of one block become one.
    Merge,
}

impl Command {
    /// The command of `EditorModel.builder_kind`, `None` for 0 and unknown codes.
    const fn from_code(code: i32) -> Option<Self> {
        match code {
            1 => Some(Self::Culet),
            2 => Some(Self::Break),
            3 => Some(Self::Split),
            4 => Some(Self::Merge),
            _ => None,
        }
    }

    /// The value of `EditorModel.builder_kind` while this command's window is open.
    const fn code(self) -> i32 {
        match self {
            Self::Culet => 1,
            Self::Break => 2,
            Self::Split => 3,
            Self::Merge => 4,
        }
    }

    /// The family the command's builder and gate run as.
    const fn family(self) -> MoveFamily {
        match self {
            Self::Culet => MoveFamily::Culet,
            Self::Break => MoveFamily::BreakFacets,
            Self::Split => MoveFamily::Split,
            Self::Merge => MoveFamily::Merge,
        }
    }

    /// Whether the command acts on one tier of the table.
    const fn needs_tier(self) -> bool {
        matches!(self, Self::Split | Self::Merge)
    }

    /// The window's title; `code` is the code of the tier it acts on, once known.
    fn title(self, code: Option<&str>) -> String {
        match (self, code) {
            (Self::Culet, _) => "Add Culet Facets".to_owned(),
            (Self::Break, _) => "Add Break Facets".to_owned(),
            (Self::Split, Some(code)) => format!("Split {code}"),
            (Self::Split, None) => "Split Tier".to_owned(),
            (Self::Merge, Some(code)) => format!("Merge {code} with"),
            (Self::Merge, None) => "Merge with".to_owned(),
        }
    }
}

/// What the window's controls hold.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Inputs {
    /// Position in the "Index Set" list.
    index_set: usize,
    /// 0 pavilion, 1 crown (break facets).
    side: usize,
    /// The tooth offset of a split, 1 to 3.
    teeth: i32,
    /// The angle field, a magnitude in degrees from the horizontal.
    angle_text: String,
    /// Position in the "Meet At" list.
    meet: usize,
    /// Position in the merge partner list.
    partner: usize,
}

impl Inputs {
    /// Whether `other` asks for the same stone, apart from which corner is picked.
    fn same_choice(&self, other: &Self) -> bool {
        self.index_set == other.index_set
            && self.side == other.side
            && self.teeth == other.teeth
            && self.angle_text == other.angle_text
            && self.partner == other.partner
    }
}

/// The lists the window chooses from, fixed when it opens.
#[derive(Debug, Clone)]
struct Choices {
    /// Index sets, per side (one side for culet facets, pavilion then crown for break facets).
    sets: Vec<Vec<Vec<f64>>>,
    /// The "Index Set" labels, aligned with `sets`.
    labels: Vec<Vec<String>>,
    /// The merge partners, as positions in the design, closest angle first.
    partners: Vec<usize>,
}

impl Choices {
    /// No lists.
    const fn none() -> Self {
        Self {
            sets: Vec::new(),
            labels: Vec::new(),
            partners: Vec::new(),
        }
    }

    /// The index set at position `at` on `side`.
    fn set(&self, side: usize, at: usize) -> Option<&[f64]> {
        self.sets.get(side)?.get(at).map(Vec::as_slice)
    }
}

/// Why the inputs cannot be cut, in the words of the popover.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Refusal {
    /// The sentence.
    text: String,
    /// Whether it is about the angle field, which then shows it under itself and turns red.
    on_angle: bool,
    /// Whether the command does not apply to this design or side at all.
    not_applicable: bool,
}

impl Refusal {
    /// A reason about no field in particular.
    fn general(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            on_angle: false,
            not_applicable: false,
        }
    }

    /// A reason about the angle field.
    fn angle(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            on_angle: true,
            not_applicable: false,
        }
    }

    /// The popover's sentence for a refusal of a builder or of the gate.
    ///
    /// `design` is the design the refusal's tier positions refer to.
    fn of(refusal: &BuildRefusal, design: &Design) -> Self {
        Self {
            text: refusal_sentence(refusal, design),
            on_angle: matches!(refusal, BuildRefusal::AngleNotAllowed),
            not_applicable: matches!(refusal, BuildRefusal::NotApplicable),
        }
    }

    /// The reason for a stone with no corner for the new facets: the gate's own words.
    fn no_meet_point(design: &Design) -> Self {
        let gate = BuildRefusal::Gate(GateFailure::whole(GateFailureKind::MoreFloatingTiers));
        Self::of(&gate, design)
    }
}

/// A stone that can be cut, with the words of its undo step and its toast.
#[derive(Debug, Clone)]
struct Ready {
    /// The design as the gate passed it.
    design: Design,
    /// The words the history shows for the step.
    history_label: String,
    /// The toast after the step.
    done_text: String,
}

/// What the inputs come to.
#[derive(Debug, Clone)]
enum Verdict {
    /// The stone can be cut.
    Ready(Box<Ready>),
    /// It cannot, and why.
    Refused(Refusal),
}

/// Everything a build of one set of inputs says to the window.
#[derive(Debug, Clone)]
struct Outcome {
    /// The inputs the build was made for, with the corner that was chosen.
    inputs: Inputs,
    /// Whether the window's index set and angle are to be replaced (the opening and a change of
    /// side); the user's own typing is never overwritten otherwise.
    reset: bool,
    /// The "Index Set" labels.
    index_labels: Vec<String>,
    /// The "Meet At" labels.
    meets: Vec<String>,
    /// Whether "Meet At" can be used.
    meets_enabled: bool,
    /// What "Meet At" reads while it cannot be used.
    meets_placeholder: String,
    /// The line about what the command makes.
    note: String,
    /// The hint after the angle field.
    angle_hint: String,
    /// The verdict.
    verdict: Verdict,
}

impl Outcome {
    /// An outcome for `inputs` that says nothing yet.
    fn blank(inputs: &Inputs) -> Self {
        Self {
            inputs: inputs.clone(),
            reset: false,
            index_labels: Vec::new(),
            meets: Vec::new(),
            meets_enabled: false,
            meets_placeholder: NO_MEET_PLACEHOLDER.to_owned(),
            note: String::new(),
            angle_hint: String::new(),
            verdict: Verdict::Refused(Refusal::general(String::new())),
        }
    }

    /// This outcome, refused with `refusal`.
    fn refused(mut self, refusal: Refusal) -> Self {
        self.verdict = Verdict::Refused(refusal);
        self
    }
}

/// The words fixed when a window opens.
#[derive(Debug, Clone)]
struct Statics {
    /// The title.
    title: String,
    /// The first line.
    intro: String,
    /// The merge partners, as "P3 · 44.40°".
    partners: Vec<String>,
}

/// What opening a window found.
#[derive(Debug, Clone)]
struct Opened {
    /// The fixed words.
    statics: Statics,
    /// The lists.
    choices: Choices,
    /// The inputs the window starts with.
    inputs: Inputs,
}

/// A corner the builder can cut to.
#[derive(Debug, Clone)]
struct Candidate {
    /// The "Meet At" label.
    label: String,
    /// The built, ungated seed.
    seed: Seed,
}

/// A list position or count as the `int` of a Slint property.
fn to_i32(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// A list position from the model, 0 for a negative one.
fn to_usize(value: i32) -> usize {
    usize::try_from(value).unwrap_or(0)
}

/// The number as a tooth position: whole numbers without decimals.
fn tooth_text(tooth: f64) -> String {
    if (tooth - tooth.round()).abs() < SAME_TOOTH {
        format!("{tooth:.0}")
    } else {
        format!("{tooth:.2}")
    }
}

/// `value` rounded up to a tenth of a degree, so a printed minimum is always allowed.
fn ceil_tenth(value: f64) -> f64 {
    (value * 10.0).ceil() / 10.0
}

/// The typed angle, a plain number above 0 and below 90.
fn read_angle(text: &str) -> Option<f64> {
    let value = text.trim().parse::<f64>().ok()?;
    (value.is_finite() && value > 0.0 && value < MAX_TYPED_ANGLE_DEG).then_some(value)
}

/// The lowest angle a new pavilion facet may have: the critical angle and the safety margin.
fn angle_floor(base: &BaseAnalysis) -> f64 {
    base.material.critical_angle_deg + SAFE_MARGIN_DEG
}

/// The sentence for a pavilion angle under the floor.
fn floor_text(base: &BaseAnalysis) -> String {
    format!(
        "A pavilion facet must be at least {:.1}\u{b0}, 2\u{b0} above the critical angle.",
        ceil_tenth(angle_floor(base))
    )
}

/// Whether two index sets name the same teeth.
fn same_teeth(left: &[f64], right: &[f64]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut first = left.to_vec();
    let mut second = right.to_vec();
    first.sort_by(f64::total_cmp);
    second.sort_by(f64::total_cmp);
    first
        .iter()
        .zip(&second)
        .all(|(one, other)| (one - other).abs() < SAME_TOOTH)
}

/// The "Index Set" label of `set`: its teeth, and the tier that already has them.
fn set_label(base: &BaseAnalysis, set: &[f64]) -> String {
    let shown: Vec<String> = set
        .iter()
        .take(SET_LABEL_TEETH)
        .map(|&tooth| tooth_text(tooth))
        .collect();
    let mut text = shown.join(", ");
    if set.len() > SET_LABEL_TEETH {
        text = format!("{text} \u{2026}");
    }
    let held = base
        .design
        .tiers
        .iter()
        .position(|tier| same_teeth(&tier.indices, set));
    match held.and_then(|tier| base.code_of(tier)) {
        Some(code) => format!("{text} (as {code})"),
        None => text,
    }
}

/// The labels of `sets`.
fn set_labels(base: &BaseAnalysis, sets: &[Vec<f64>]) -> Vec<String> {
    sets.iter().map(|set| set_label(base, set)).collect()
}

/// Labels that are all different: a repeated label gets its number.
fn make_unique(labels: Vec<String>) -> Vec<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let totals: Vec<usize> = labels
        .iter()
        .map(|label| labels.iter().filter(|other| *other == label).count())
        .collect();
    labels
        .into_iter()
        .zip(totals)
        .map(|(label, total)| {
            if total < 2 {
                return label;
            }
            let count = seen.entry(label.clone()).or_insert(0);
            *count += 1;
            format!("{label} ({count})")
        })
        .collect()
}

/// The "Meet At" label of a built seed: the tiers that form its corner.
fn corner_label(seed: &Seed) -> String {
    let codes: Vec<&str> = seed
        .params
        .tier_codes
        .iter()
        .skip(1)
        .map(String::as_str)
        .collect();
    if codes.is_empty() {
        "Corner".to_owned()
    } else {
        format!("{} corner", codes.join(" \u{b7} "))
    }
}

/// The code of the tier a seed added.
fn new_tier_code(seed: &Seed) -> String {
    seed.params
        .tier_codes
        .first()
        .cloned()
        .unwrap_or_else(|| "the new tier".to_owned())
}

/// The pavilion tiers with a real facet angle (no flat culet), as positions.
fn pavilion_facets(base: &BaseAnalysis) -> Vec<usize> {
    facet_tiers(base, Block::Pavilion)
}

/// The tiers of `block` with a facet angle (neither horizontal nor girdle), as positions.
fn facet_tiers(base: &BaseAnalysis, block: Block) -> Vec<usize> {
    base.tiers_of_block(block)
        .into_iter()
        .filter(|&tier| {
            base.design.tiers.get(tier).is_some_and(|held| {
                !is_horizontal_angle(held.angle_deg) && !is_girdle_angle(held.angle_deg)
            })
        })
        .collect()
}

/// The lowest angle among the pavilion facet tiers, as a magnitude.
fn lowest_pavilion_angle(base: &BaseAnalysis) -> Option<f64> {
    pavilion_facets(base)
        .into_iter()
        .filter_map(|tier| base.design.tiers.get(tier))
        .map(|held| held.angle_deg.abs())
        .min_by(f64::total_cmp)
}

/// The break angle offered first on `side` (0 pavilion, 1 crown): the main tier's angle, steeper by
/// the first step of the builder's grid.
fn default_break_angle(base: &BaseAnalysis, side: usize) -> String {
    let block = if side == 0 {
        Block::Pavilion
    } else {
        Block::Crown
    };
    let main = facet_tiers(base, block)
        .into_iter()
        .filter_map(|tier| base.design.tiers.get(tier))
        .min_by_key(|held| held.indices.len())
        .map(|held| held.angle_deg.abs());
    let angle = main.map_or(FALLBACK_BREAK_ANGLE_DEG, |main| {
        (main + BREAK_ANGLE_STEPS_DEG[0]).min(MAX_DEFAULT_BREAK_ANGLE_DEG)
    });
    format_angle_text(angle, "")
}

/// The design with `built` passed through the whole gate: the gated design, or why not.
fn gated(base: &BaseAnalysis, seed: &Seed, family: MoveFamily) -> Result<Design, Refusal> {
    match check_stone(base, &seed.design, family, GateRules::default()) {
        Ok(stone) => Ok(stone.design),
        Err(failure) => Err(Refusal::of(&BuildRefusal::Gate(failure), &seed.design)),
    }
}

/// The verdict for one built seed.
fn single_verdict(
    base: &BaseAnalysis,
    built: Result<Seed, BuildRefusal>,
    family: MoveFamily,
    words: (String, String),
) -> Verdict {
    match built {
        Err(refusal) => Verdict::Refused(Refusal::of(&refusal, &base.design)),
        Ok(seed) => match gated(base, &seed, family) {
            Ok(design) => Verdict::Ready(Box::new(Ready {
                design,
                history_label: words.0,
                done_text: words.1,
            })),
            Err(refusal) => Verdict::Refused(refusal),
        },
    }
}

/// Builds every corner rank the builder offers, up to [`MEET_CHOICES`].
///
/// A rank with no corner is skipped; any other refusal does not depend on the rank and ends the
/// list. Returns the corners found and, when there are none, why.
fn enumerate(
    mut build_rank: impl FnMut(usize) -> Result<Seed, BuildRefusal>,
) -> (Vec<Candidate>, Option<BuildRefusal>) {
    let mut found: Vec<Candidate> = Vec::new();
    let mut refusal: Option<BuildRefusal> = None;
    for rank in 0..MEET_CHOICES {
        match build_rank(rank) {
            Ok(seed) => {
                let label = corner_label(&seed);
                found.push(Candidate { label, seed });
            }
            Err(BuildRefusal::NoCorner) => {
                refusal.get_or_insert(BuildRefusal::NoCorner);
            }
            Err(other) => {
                refusal = Some(other);
                break;
            }
        }
    }
    (found, refusal)
}

/// The words of the undo step and the toast for a seed of `command`.
fn add_words(command: Command, seed: &Seed) -> (String, String) {
    let code = new_tier_code(seed);
    match command {
        Command::Break => (
            "Add break facets".to_owned(),
            format!("Added break facets as {code}. Undo takes them back."),
        ),
        _ => (
            "Add culet facets".to_owned(),
            format!("Added culet facets as {code}. Undo takes them back."),
        ),
    }
}

/// Picks the corner to show among the ones found and gates it.
///
/// With `keep` set only that corner is tried, as the user chose it. Otherwise the corners are tried
/// in order and the first that passes the gate is shown; when none does, the first refusal stands.
fn choose(
    mut out: Outcome,
    base: &BaseAnalysis,
    command: Command,
    found: &[Candidate],
    refusal: Option<&BuildRefusal>,
    keep: Option<usize>,
) -> Outcome {
    if found.is_empty() {
        out.meets_enabled = false;
        out.inputs.meet = 0;
        let (placeholder, reason) = match refusal {
            Some(other) if *other != BuildRefusal::NoCorner => {
                (NO_MEET_PLACEHOLDER, refusal_for(base, other, command))
            }
            _ => (NO_CORNER_PLACEHOLDER, Refusal::no_meet_point(&base.design)),
        };
        placeholder.clone_into(&mut out.meets_placeholder);
        return out.refused(reason);
    }
    out.meets = make_unique(found.iter().map(|one| one.label.clone()).collect());
    out.meets_enabled = true;
    let order: Vec<usize> = keep
        .filter(|&at| at < found.len())
        .map_or_else(|| (0..found.len()).collect(), |at| vec![at]);
    let mut first_failure: Option<(usize, Refusal)> = None;
    for at in order {
        let Some(candidate) = found.get(at) else {
            continue;
        };
        match gated(base, &candidate.seed, command.family()) {
            Ok(design) => {
                let (history_label, done_text) = add_words(command, &candidate.seed);
                out.inputs.meet = at;
                out.verdict = Verdict::Ready(Box::new(Ready {
                    design,
                    history_label,
                    done_text,
                }));
                return out;
            }
            Err(failure) => {
                if first_failure.is_none() {
                    first_failure = Some((at, failure));
                }
            }
        }
    }
    let (at, failure) = first_failure.unwrap_or_else(|| (0, Refusal::no_meet_point(&base.design)));
    out.inputs.meet = at;
    out.refused(failure)
}

/// The popover's sentence for a refusal of the builder of `command`.
fn refusal_for(base: &BaseAnalysis, refusal: &BuildRefusal, command: Command) -> Refusal {
    if *refusal == BuildRefusal::NotApplicable {
        let text = if command == Command::Break {
            "This side has no wide main tier that reaches the girdle."
        } else {
            "This design has no pavilion facets to cut into."
        };
        return Refusal {
            text: text.to_owned(),
            on_angle: false,
            not_applicable: true,
        };
    }
    Refusal::of(refusal, &base.design)
}

/// The outcome of Add Culet Facets and Add Break Facets for `inputs`.
fn evaluate_add(
    base: &BaseAnalysis,
    choices: &Choices,
    inputs: &Inputs,
    keep: Option<usize>,
    command: Command,
) -> Outcome {
    let mut out = Outcome::blank(inputs);
    let crown = command == Command::Break && inputs.side == 1;
    let (block, side) = if crown {
        (Block::Crown, 1)
    } else {
        (Block::Pavilion, 0)
    };
    out.index_labels = choices.labels.get(side).cloned().unwrap_or_default();
    out.angle_hint = if crown {
        "from the horizontal".to_owned()
    } else {
        format!("at least {:.1}\u{b0}", ceil_tenth(angle_floor(base)))
    };
    let Some(angle) = read_angle(&inputs.angle_text) else {
        return out.refused(Refusal::angle(ANGLE_NOT_A_NUMBER));
    };
    if !crown && angle < angle_floor(base) {
        return out.refused(Refusal::angle(floor_text(base)));
    }
    let Some(set) = choices.set(side, inputs.index_set) else {
        return out.refused(Refusal::of(&BuildRefusal::NoIndexSet, &base.design));
    };
    let (found, refusal) = if command == Command::Culet {
        let Some(lowest) = lowest_pavilion_angle(base) else {
            return out.refused(refusal_for(base, &BuildRefusal::NotApplicable, command));
        };
        if angle >= lowest {
            return out.refused(Refusal::angle(format!(
                "The angle must be below {lowest:.2}\u{b0}, the lowest pavilion angle."
            )));
        }
        enumerate(|rank| {
            culet::build(
                base,
                &CuletParams {
                    index_set: set.to_vec(),
                    shallower_by_deg: lowest - angle,
                    corner_rank: rank,
                },
            )
        })
    } else {
        let signed = if crown { angle } else { -angle };
        enumerate(|rank| {
            break_facets::build(
                base,
                &BreakParams {
                    block,
                    index_set: set.to_vec(),
                    angle_deg: signed,
                    corner_rank: rank,
                },
            )
        })
    };
    choose(out, base, command, &found, refusal.as_ref(), keep)
}

/// The line under a split's fields: what the pair of tiers will be.
fn split_note(design: &Design, tier: usize, teeth: i32, code: &str) -> String {
    let word = if teeth == 1 { "tooth" } else { "teeth" };
    match split_index_sets(design, tier, teeth) {
        Some((own, Some(_))) => format!(
            "{code} becomes two tiers of {} facets, {teeth} {word} either side.",
            own.len()
        ),
        Some((own, None)) => format!(
            "{code} stays one tier and holds both sets, {} facets, {teeth} {word} either side.",
            own.len()
        ),
        None => String::new(),
    }
}

/// The outcome of Split Tier for `inputs`.
fn evaluate_split(base: &BaseAnalysis, tier: usize, inputs: &Inputs) -> Outcome {
    let mut out = Outcome::blank(inputs);
    "for both new tiers".clone_into(&mut out.angle_hint);
    let Some(old) = base.design.tiers.get(tier) else {
        return out.refused(Refusal::general(NO_TIER_TEXT));
    };
    if base.block_of(tier) != Some(Block::Pavilion) {
        return out.refused(Refusal::general("Only a pavilion tier can be split."));
    }
    let code = base.code_of(tier).unwrap_or("The tier").to_owned();
    let Some(angle) = read_angle(&inputs.angle_text) else {
        return out.refused(Refusal::angle(ANGLE_NOT_A_NUMBER));
    };
    let old_magnitude = old.angle_deg.abs();
    let offset = angle - old_magnitude;
    let offset = if offset.abs() < ZERO_OFFSET_DEG {
        0.0
    } else {
        offset
    };
    if offset != 0.0 && angle < angle_floor(base) {
        return out.refused(Refusal::angle(floor_text(base)));
    }
    out.note = split_note(&base.design, tier, inputs.teeth, &code);
    let params = SplitParams {
        tier,
        teeth: inputs.teeth,
        angle_offset_deg: offset,
    };
    let words = (
        format!("Split {code}"),
        format!("Split {code} into two tiers. Undo takes it back."),
    );
    out.verdict = single_verdict(base, split::build(base, &params), MoveFamily::Split, words);
    out
}

/// The line under the merge list: what the merged tier will be.
fn merge_note(base: &BaseAnalysis, seed: &Seed, tier: usize, partner: usize) -> String {
    let kept = base.code_of(tier).unwrap_or("The tier");
    let merged = base.code_of(partner).unwrap_or("the other tier");
    let angle = seed.params.angle_deg.map_or(0.0, f64::abs);
    format!(
        "{kept} and {merged} become one tier of {} facets at {angle:.2}\u{b0}.",
        seed.params.index_set.len()
    )
}

/// The outcome of Merge with for `inputs`.
fn evaluate_merge(base: &BaseAnalysis, tier: usize, choices: &Choices, inputs: &Inputs) -> Outcome {
    let mut out = Outcome::blank(inputs);
    let Some(&partner) = choices.partners.get(inputs.partner) else {
        return out.refused(Refusal::of(&BuildRefusal::NoMergePartner, &base.design));
    };
    let built = merge::build(base, &MergeParams { tier, partner });
    if let Ok(seed) = &built {
        out.note = merge_note(base, seed, tier, partner);
    }
    let kept = base.code_of(tier).unwrap_or("the tier");
    let merged = base.code_of(partner).unwrap_or("the other tier");
    let words = (
        format!("Merge {kept} with {merged}"),
        format!("Merged {merged} into {kept}. Undo takes it back."),
    );
    out.verdict = single_verdict(base, built, MoveFamily::Merge, words);
    out
}

/// The outcome of `command` for `inputs`.
fn evaluate(
    base: &BaseAnalysis,
    command: Command,
    tier: usize,
    choices: &Choices,
    inputs: &Inputs,
    keep: Option<usize>,
) -> Outcome {
    match command {
        Command::Culet | Command::Break => evaluate_add(base, choices, inputs, keep, command),
        Command::Split => evaluate_split(base, tier, inputs),
        Command::Merge => evaluate_merge(base, tier, choices, inputs),
    }
}

/// The tiers `merge::build` accepts as partners of `tier`, closest angle first.
fn merge_partners(base: &BaseAnalysis, tier: usize) -> Vec<usize> {
    let Some(mine) = base.design.tiers.get(tier).map(|held| held.angle_deg) else {
        return Vec::new();
    };
    let block = base.block_of(tier);
    let gap = |other: usize| {
        base.design
            .tiers
            .get(other)
            .map_or(f64::INFINITY, |held| (held.angle_deg - mine).abs())
    };
    let mut near: Vec<usize> = (0..base.tier_count())
        .filter(|&other| {
            other != tier && base.block_of(other) == block && gap(other) <= MERGE_MAX_ANGLE_GAP_DEG
        })
        .collect();
    near.sort_by(|&one, &other| gap(one).total_cmp(&gap(other)).then(one.cmp(&other)));
    near.into_iter()
        .filter(|&other| {
            merge::build(
                base,
                &MergeParams {
                    tier,
                    partner: other,
                },
            )
            .is_ok()
        })
        .take(PARTNER_CHOICES)
        .collect()
}

/// What opening Add Culet Facets finds.
fn open_culet(base: &BaseAnalysis) -> Opened {
    let facets = pavilion_facets(base);
    let sets = index_candidates(base, Block::Pavilion, &facets);
    let last = facets
        .last()
        .and_then(|&tier| base.code_of(tier))
        .unwrap_or("the last pavilion tier");
    let angle_text = lowest_pavilion_angle(base).map_or_else(String::new, |lowest| {
        format_angle_text(lowest - CULET_ANGLE_STEPS_DEG[0], "")
    });
    Opened {
        statics: Statics {
            title: Command::Culet.title(None),
            intro: format!(
                "New facets near the culet, cut to a meet point after {last}. Shown as a ghost on the stone."
            ),
            partners: Vec::new(),
        },
        choices: Choices {
            labels: vec![set_labels(base, &sets)],
            sets: vec![sets],
            partners: Vec::new(),
        },
        inputs: start_inputs(angle_text, 1),
    }
}

/// What opening Add Break Facets finds.
fn open_break(base: &BaseAnalysis) -> Opened {
    let girdle = base.tiers_of_block(Block::Girdle);
    let pavilion = index_candidates(base, Block::Pavilion, &girdle);
    let crown = index_candidates(base, Block::Crown, &girdle);
    Opened {
        statics: Statics {
            title: Command::Break.title(None),
            intro: "New facets between the girdle and the main facets, cut to a meet point on the girdle line. Shown as a ghost on the stone.".to_owned(),
            partners: Vec::new(),
        },
        choices: Choices {
            labels: vec![set_labels(base, &pavilion), set_labels(base, &crown)],
            sets: vec![pavilion, crown],
            partners: Vec::new(),
        },
        inputs: start_inputs(default_break_angle(base, 0), 1),
    }
}

/// What opening Split Tier on `tier` finds.
fn open_split(base: &BaseAnalysis, tier: usize) -> Opened {
    let code = base.code_of(tier).unwrap_or("The tier");
    let angle_text = base
        .design
        .tiers
        .get(tier)
        .map_or_else(String::new, |held| format_angle_text(held.angle_deg, ""));
    Opened {
        statics: Statics {
            title: Command::Split.title(base.code_of(tier)),
            intro: format!(
                "Each {code} facet becomes two, turned apart by the tooth offset; both keep {code}'s meet."
            ),
            partners: Vec::new(),
        },
        choices: Choices::none(),
        inputs: start_inputs(angle_text, 1),
    }
}

/// What opening Merge with on `tier` finds.
fn open_merge(base: &BaseAnalysis, tier: usize) -> Opened {
    let code = base.code_of(tier).unwrap_or("The tier");
    let partners = merge_partners(base, tier);
    let labels = partners
        .iter()
        .map(|&other| {
            let angle = base
                .design
                .tiers
                .get(other)
                .map_or(0.0, |held| held.angle_deg.abs());
            format!(
                "{} \u{b7} {angle:.2}\u{b0}",
                base.code_of(other).unwrap_or("tier")
            )
        })
        .collect();
    Opened {
        statics: Statics {
            title: Command::Merge.title(base.code_of(tier)),
            intro: format!(
                "The tier you choose is merged into {code}: one tier with both index sets and the mean angle. Shown as a ghost on the stone."
            ),
            partners: labels,
        },
        choices: Choices {
            partners,
            ..Choices::none()
        },
        inputs: start_inputs(String::new(), 1),
    }
}

/// The inputs a window starts with.
const fn start_inputs(angle_text: String, teeth: i32) -> Inputs {
    Inputs {
        index_set: 0,
        side: 0,
        teeth,
        angle_text,
        meet: 0,
        partner: 0,
    }
}

/// What `run_open` found when the stone could be read.
struct Found {
    /// The analysis of the stone, kept for the next command.
    base: Arc<BaseAnalysis>,
    /// The lists and the first inputs.
    opened: Opened,
    /// The first build.
    outcome: Outcome,
}

/// What `run_open` found.
enum OpenResult {
    /// The design does not solve.
    Unreadable,
    /// The stone was read.
    Opened(Box<Found>),
}

/// Reads the stone (unless `cached`) and builds the first stone of `command`. Runs on a worker.
fn run_open(
    design: &Design,
    material: &GemMaterial,
    cached: Option<Arc<BaseAnalysis>>,
    command: Command,
    tier: usize,
) -> OpenResult {
    let base = match cached {
        Some(base) => base,
        None => match BaseAnalysis::build(design, material) {
            Some(base) => Arc::new(base),
            None => return OpenResult::Unreadable,
        },
    };
    let mut opened = match command {
        Command::Culet => open_culet(&base),
        Command::Break => open_break(&base),
        Command::Split => open_split(&base, tier),
        Command::Merge => open_merge(&base, tier),
    };
    let mut outcome = evaluate(&base, command, tier, &opened.choices, &opened.inputs, None);
    if command == Command::Break && is_not_applicable(&outcome) {
        // The pavilion side has no wide main tier: try the crown side before giving up.
        let mut crown = opened.inputs.clone();
        crown.side = 1;
        crown.angle_text = default_break_angle(&base, 1);
        let second = evaluate(&base, command, tier, &opened.choices, &crown, None);
        if !is_not_applicable(&second) {
            opened.inputs = crown;
            outcome = second;
        }
    }
    outcome.reset = true;
    OpenResult::Opened(Box::new(Found {
        base,
        opened,
        outcome,
    }))
}

/// Whether the outcome is a refusal because the command does not apply.
const fn is_not_applicable(outcome: &Outcome) -> bool {
    matches!(&outcome.verdict, Verdict::Refused(refusal) if refusal.not_applicable)
}

/// What a worker needs to build new inputs.
struct UpdateJob {
    /// The analysis of the open design.
    base: Arc<BaseAnalysis>,
    /// The lists of the window.
    choices: Arc<Choices>,
    /// The command.
    command: Command,
    /// The tier of Split and Merge.
    tier: usize,
    /// The inputs asked for.
    wanted: Inputs,
    /// The inputs of the build before.
    previous: Inputs,
}

/// Builds `job.wanted`. Runs on a worker.
fn run_update(job: &UpdateJob) -> Outcome {
    let mut inputs = job.wanted.clone();
    let mut keep = inputs.same_choice(&job.previous).then_some(inputs.meet);
    let reset = if job.command == Command::Break && inputs.side != job.previous.side {
        // The other side has its own index sets and its own first angle.
        inputs.index_set = 0;
        inputs.angle_text = default_break_angle(&job.base, inputs.side);
        keep = None;
        true
    } else {
        false
    };
    let mut outcome = evaluate(
        &job.base,
        job.command,
        job.tier,
        &job.choices,
        &inputs,
        keep,
    );
    outcome.reset = reset;
    outcome
}

// --- The UI side ---------------------------------------------------------------------------

/// The editor's shared state, found again on the UI thread by a worker's continuation.
#[derive(Clone)]
struct Services {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
}

/// What the open window was made for.
struct Session {
    command: Command,
    tier: usize,
    /// The design generation the stone was read at.
    generation: u64,
    base: Arc<BaseAnalysis>,
    choices: Arc<Choices>,
    /// The inputs of the build asked for last.
    shown: Inputs,
    /// The stone of the inputs last built, when it can be cut.
    ready: Option<(Inputs, Ready)>,
    /// "Add" was pressed while the stone of the inputs was still being built.
    wants_apply: bool,
    /// Whether a ghost of this window is on the stone.
    ghost: bool,
}

thread_local! {
    static SERVICES: RefCell<Option<Services>> = const { RefCell::new(None) };
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static BASE_CACHE: RefCell<Option<(u64, Arc<BaseAnalysis>)>> = const { RefCell::new(None) };
}

/// The editor's shared state, once the callbacks are set up.
fn services() -> Option<Services> {
    SERVICES.with(|cell| cell.borrow().clone())
}

/// The analysis of the design at `generation`, when one was kept.
fn cached_base(generation: u64) -> Option<Arc<BaseAnalysis>> {
    BASE_CACHE.with(|cell| {
        cell.borrow()
            .as_ref()
            .filter(|(kept, _)| *kept == generation)
            .map(|(_, base)| Arc::clone(base))
    })
}

/// Keeps the analysis of the design at `generation`.
fn keep_base(generation: u64, base: &Arc<BaseAnalysis>) {
    BASE_CACHE.with(|cell| *cell.borrow_mut() = Some((generation, Arc::clone(base))));
}

/// A list for a Slint `[string]` property.
fn strings(items: &[String]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .iter()
            .map(|item| SharedString::from(item.as_str()))
            .collect::<Vec<_>>(),
    ))
}

/// The inputs the window holds now.
fn read_inputs(model: &EditorModel<'_>) -> Inputs {
    Inputs {
        index_set: to_usize(model.get_builder_index_set()),
        side: to_usize(model.get_builder_side()),
        teeth: model.get_builder_teeth().clamp(1, 3),
        angle_text: model.get_builder_angle().to_string(),
        meet: to_usize(model.get_builder_meet()),
        partner: to_usize(model.get_builder_partner()),
    }
}

/// Puts the build `outcome` into the window.
fn push_outcome(model: &EditorModel<'_>, outcome: &Outcome) {
    model.set_builder_index_sets(strings(&outcome.index_labels));
    model.set_builder_meets(strings(&outcome.meets));
    model.set_builder_meets_enabled(outcome.meets_enabled);
    model.set_builder_meets_placeholder(outcome.meets_placeholder.as_str().into());
    model.set_builder_meet(to_i32(outcome.inputs.meet));
    model.set_builder_note(outcome.note.as_str().into());
    model.set_builder_angle_hint(outcome.angle_hint.as_str().into());
    if outcome.reset {
        model.set_builder_index_set(to_i32(outcome.inputs.index_set));
        model.set_builder_side(to_i32(outcome.inputs.side));
        model.set_builder_angle(outcome.inputs.angle_text.as_str().into());
    }
    match &outcome.verdict {
        Verdict::Ready(_) => {
            model.set_builder_status(STATUS_READY);
            model.set_builder_refusal(SharedString::new());
            model.set_builder_refusal_on_angle(false);
        }
        Verdict::Refused(refusal) => {
            model.set_builder_status(STATUS_REFUSED);
            model.set_builder_refusal(refusal.text.as_str().into());
            model.set_builder_refusal_on_angle(refusal.on_angle);
        }
    }
}

/// Empties the window's properties and marks it closed. Does not touch the ghost.
fn clear_window(model: &EditorModel<'_>) {
    model.set_builder_kind(0);
    model.set_builder_status(STATUS_IDLE);
    model.set_builder_title(SharedString::new());
    model.set_builder_intro(SharedString::new());
    model.set_builder_index_sets(strings(&[]));
    model.set_builder_meets(strings(&[]));
    model.set_builder_partners(strings(&[]));
    model.set_builder_meets_enabled(false);
    model.set_builder_meets_placeholder(SharedString::new());
    model.set_builder_note(SharedString::new());
    model.set_builder_angle_hint(SharedString::new());
    model.set_builder_refusal(SharedString::new());
    model.set_builder_refusal_on_angle(false);
    model.set_builder_index_set(0);
    model.set_builder_meet(0);
    model.set_builder_partner(0);
    model.set_builder_side(0);
    model.set_builder_teeth(1);
    model.set_builder_angle(SharedString::new());
}

/// Draws the real design again over a ghost of this window.
fn revert_ghost(ui: &MainWindow, services: &Services) {
    if let Ok(state) = services.state.try_borrow() {
        submit_preview_replan(
            ui,
            &services.render_ctx,
            &services.preview_state,
            &services.solid_last_solved,
            &state,
            BTreeSet::new(),
            false,
        );
    }
}

/// Closes the window's state: drops the session and every result still on its way, takes the ghost
/// off the stone when `revert` is set.
fn close_session(ui: &MainWindow, services: &Services, revert: bool) {
    SERIAL.fetch_add(1, Ordering::SeqCst);
    let session = SESSION.with(|cell| cell.borrow_mut().take());
    if revert && session.is_some_and(|held| held.ghost) {
        revert_ghost(ui, services);
    }
    clear_window(&ui.global::<EditorModel>());
}

/// The material of `design` as the tracer sees it.
fn material_of(design: &Design, custom: &[GemMaterial]) -> GemMaterial {
    resolved_gem_material_for_design(
        &design.material,
        &EditorMaterialLookup::new(custom),
        &design.render_effects,
    )
}

/// The custom materials of the app.
fn custom_materials(services: &Services) -> Vec<GemMaterial> {
    services
        .render_ctx
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .custom_materials
        .as_ref()
        .clone()
}

/// The design and generation of the open design, `None` while the editor state is borrowed.
fn open_design(services: &Services) -> Option<(Design, u64)> {
    let state = services.state.try_borrow().ok()?;
    Some((state.design.clone(), state.current_generation()))
}

/// What a request to open a window carries to its continuation.
#[derive(Clone, Copy)]
struct OpenRequest {
    command: Command,
    tier: usize,
    generation: u64,
    palette: bool,
}

/// Opens `command`'s window for the tier row `tier` (-1 for the Add menu's commands).
///
/// From the command palette (`palette`) there is no window yet: a refusal is a toast, and a stone
/// that can be cut asks the toolbar or the row to show the window.
fn start_open(ui: &MainWindow, command: Command, tier: i32, palette: bool) {
    let Some(services) = services() else {
        return;
    };
    close_session(ui, &services, true);
    let Some((design, generation)) = open_design(&services) else {
        show_toast(ui, BUSY_TEXT, "info");
        return;
    };
    let tier = if command.needs_tier() {
        let Some(tier) = usize::try_from(tier)
            .ok()
            .filter(|&row| row < design.tiers.len())
        else {
            show_toast(ui, NO_TIER_TEXT, "info");
            return;
        };
        tier
    } else {
        0
    };
    if !palette {
        let model = ui.global::<EditorModel>();
        model.set_builder_kind(command.code());
        model.set_builder_status(STATUS_OPENING);
        model.set_builder_title(command.title(None).as_str().into());
    }
    let request = OpenRequest {
        command,
        tier,
        generation,
        palette,
    };
    let serial = SERIAL.fetch_add(1, Ordering::SeqCst) + 1;
    let material = material_of(&design, &custom_materials(&services));
    let cached = cached_base(generation);
    let ui_weak = ui.as_weak();
    let spawned = std::thread::Builder::new()
        .name("manual-paths-open".to_owned())
        .spawn(move || {
            let result = run_open(&design, &material, cached, command, tier);
            let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                finish_open(&ui, serial, request, result);
            });
        });
    if spawned.is_err() {
        close_session(ui, &services, false);
        show_toast(ui, "The command could not start. Try again.", "error");
    }
}

/// Whether the design is still the one the window was made for; says so and closes if not.
fn design_unchanged(ui: &MainWindow, services: &Services, generation: u64) -> bool {
    let same = services
        .state
        .try_borrow()
        .is_ok_and(|state| state.current_generation() == generation);
    if !same {
        close_session(ui, services, true);
        show_toast(ui, STALE_TEXT, "info");
    }
    same
}

/// A worker's first stone, back on the UI thread.
fn finish_open(ui: &MainWindow, serial: u64, request: OpenRequest, result: OpenResult) {
    if SERIAL.load(Ordering::SeqCst) != serial {
        return;
    }
    let Some(services) = services() else {
        return;
    };
    if !design_unchanged(ui, &services, request.generation) {
        return;
    }
    let model = ui.global::<EditorModel>();
    let OpenResult::Opened(found) = result else {
        close_session(ui, &services, false);
        if request.palette {
            show_toast(ui, UNREADABLE_TEXT, "info");
        } else {
            model.set_builder_kind(request.command.code());
            model.set_builder_status(STATUS_REFUSED);
            model.set_builder_refusal(UNREADABLE_TEXT.into());
        }
        return;
    };
    let Found {
        base,
        opened,
        outcome,
    } = *found;
    keep_base(request.generation, &base);
    if request.palette {
        if let Verdict::Refused(refusal) = &outcome.verdict {
            close_session(ui, &services, false);
            show_toast(ui, &refusal.text, "info");
            return;
        }
        model.set_builder_kind(request.command.code());
    }
    model.set_builder_title(opened.statics.title.as_str().into());
    model.set_builder_intro(opened.statics.intro.as_str().into());
    model.set_builder_partners(strings(&opened.statics.partners));
    model.set_builder_teeth(opened.inputs.teeth);
    model.set_builder_partner(0);
    push_outcome(&model, &outcome);
    let mut session = Session {
        command: request.command,
        tier: request.tier,
        generation: request.generation,
        base,
        choices: Arc::new(opened.choices),
        shown: outcome.inputs.clone(),
        ready: None,
        wants_apply: false,
        ghost: false,
    };
    install_verdict(ui, &services, &mut session, outcome);
    SESSION.with(|cell| *cell.borrow_mut() = Some(session));
    if request.palette {
        model.set_builder_request_kind(request.command.code());
        model.set_builder_request_tier(to_i32(request.tier));
        model.set_builder_request_count(model.get_builder_request_count().wrapping_add(1));
    }
}

/// Keeps the stone of `outcome` in `session` and shows or takes off its ghost.
fn install_verdict(ui: &MainWindow, services: &Services, session: &mut Session, outcome: Outcome) {
    match outcome.verdict {
        Verdict::Ready(ready) => {
            let _ = submit_design_ghost_preview(
                ui,
                &services.render_ctx,
                &services.preview_state,
                &ready.design,
            );
            session.ghost = true;
            session.ready = Some((outcome.inputs, *ready));
        }
        Verdict::Refused(_) => {
            if session.ghost {
                revert_ghost(ui, services);
                session.ghost = false;
            }
            session.ready = None;
            session.wants_apply = false;
        }
    }
}

/// Builds the inputs the window holds now, unless that was already done.
fn start_update(ui: &MainWindow) {
    let Some(services) = services() else {
        return;
    };
    let model = ui.global::<EditorModel>();
    let wanted = read_inputs(&model);
    let job = SESSION.with(|cell| {
        let mut slot = cell.borrow_mut();
        let session = slot.as_mut()?;
        if session.shown == wanted {
            return None;
        }
        let previous = std::mem::replace(&mut session.shown, wanted.clone());
        Some((
            UpdateJob {
                base: Arc::clone(&session.base),
                choices: Arc::clone(&session.choices),
                command: session.command,
                tier: session.tier,
                wanted,
                previous,
            },
            session.generation,
        ))
    });
    let Some((job, generation)) = job else {
        return;
    };
    if !design_unchanged(ui, &services, generation) {
        return;
    }
    model.set_builder_status(STATUS_UPDATING);
    let serial = SERIAL.fetch_add(1, Ordering::SeqCst) + 1;
    let ui_weak = ui.as_weak();
    let spawned = std::thread::Builder::new()
        .name("manual-paths-update".to_owned())
        .spawn(move || {
            let outcome = run_update(&job);
            let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                finish_update(&ui, serial, outcome);
            });
        });
    if spawned.is_err() {
        close_session(ui, &services, true);
        show_toast(ui, "The command could not start. Try again.", "error");
    }
}

/// A worker's stone for new inputs, back on the UI thread.
fn finish_update(ui: &MainWindow, serial: u64, outcome: Outcome) {
    if SERIAL.load(Ordering::SeqCst) != serial {
        return;
    }
    let Some(services) = services() else {
        return;
    };
    let generation = SESSION.with(|cell| cell.borrow().as_ref().map(|held| held.generation));
    let Some(generation) = generation else {
        return;
    };
    if !design_unchanged(ui, &services, generation) {
        return;
    }
    push_outcome(&ui.global::<EditorModel>(), &outcome);
    // The session is taken out while the ghost is drawn, so no borrow of it is held across a call
    // that can reach Slint.
    let Some(mut session) = SESSION.with(|cell| cell.borrow_mut().take()) else {
        return;
    };
    if outcome.reset {
        session.shown = outcome.inputs.clone();
    }
    let ready = matches!(outcome.verdict, Verdict::Ready(_));
    install_verdict(ui, &services, &mut session, outcome);
    let applies = ready && std::mem::take(&mut session.wants_apply);
    SESSION.with(|cell| *cell.borrow_mut() = Some(session));
    if applies {
        apply_now(ui);
    }
}

/// "Add", "Split" or "Merge": cuts the stone of the inputs now, or as soon as it is built.
fn apply_now(ui: &MainWindow) {
    let Some(services) = services() else {
        return;
    };
    let wanted = read_inputs(&ui.global::<EditorModel>());
    let found = SESSION.with(|cell| {
        let mut slot = cell.borrow_mut();
        let session = slot.as_mut()?;
        match &session.ready {
            Some((key, ready)) if *key == wanted => Some((ready.clone(), session.generation)),
            _ => {
                session.wants_apply = true;
                None
            }
        }
    });
    match found {
        Some((ready, generation)) => commit(ui, &services, &ready, generation),
        None => start_update(ui),
    }
}

/// Puts `ready` in place as one undo step.
fn commit(ui: &MainWindow, services: &Services, ready: &Ready, generation: u64) {
    let Ok(mut state) = services.state.try_borrow_mut() else {
        show_toast(ui, BUSY_TEXT, "info");
        return;
    };
    if state.current_generation() != generation {
        drop(state);
        close_session(ui, services, true);
        show_toast(ui, STALE_TEXT, "info");
        return;
    }
    let edit = match replacement_edit(&state.design, &ready.design) {
        Ok(Some(edit)) => edit,
        Ok(None) => {
            drop(state);
            close_session(ui, services, true);
            show_toast(ui, "The design is already like this.", "info");
            return;
        }
        Err(reason) => {
            drop(state);
            show_toast(ui, &reason, "error");
            return;
        }
    };
    match state
        .session
        .try_apply_mapped(edit, Some(&ready.history_label))
    {
        Ok((change, renumbering)) => {
            // The refresh draws the real design over the ghost, so the ghost is not reverted.
            close_session(ui, services, false);
            refresh_after_renumbering_move(
                ui,
                &services.render_ctx,
                &services.preview_state,
                &services.solid_last_solved,
                &state,
                &HistoryMove::new(change, renumbering),
            );
            drop(state);
            show_toast(ui, &ready.done_text, "success");
        }
        Err(error) => {
            drop(state);
            show_toast(
                ui,
                &format!("The design cannot take this change. {error}"),
                "error",
            );
        }
    }
}

/// Finds out whether the tier row `tier` has a merge partner, for the row menu's "Merge with" item.
///
/// The answer arrives in `builder_probe_tier` and `builder_probe_partners`; until then
/// `builder_probe_tier` is -1 and the item stays usable.
fn start_probe(ui: &MainWindow, tier: i32) {
    let Some(held) = services() else {
        return;
    };
    let model = ui.global::<EditorModel>();
    model.set_builder_probe_tier(-1);
    let serial = PROBE_SERIAL.fetch_add(1, Ordering::SeqCst) + 1;
    let Some((design, generation)) = open_design(&held) else {
        return;
    };
    let Some(row) = usize::try_from(tier)
        .ok()
        .filter(|&row| row < design.tiers.len())
    else {
        model.set_builder_probe_partners(0);
        model.set_builder_probe_tier(tier);
        return;
    };
    let material = material_of(&design, &custom_materials(&held));
    let cached = cached_base(generation);
    let ui_weak = ui.as_weak();
    let _ = std::thread::Builder::new()
        .name("manual-paths-probe".to_owned())
        .spawn(move || {
            let base = cached.or_else(|| BaseAnalysis::build(&design, &material).map(Arc::new));
            let partners = base
                .as_ref()
                .map_or(0, |base| merge_partners(base, row).len());
            let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                if PROBE_SERIAL.load(Ordering::SeqCst) != serial {
                    return;
                }
                let Some(services) = services() else {
                    return;
                };
                let current = services
                    .state
                    .try_borrow()
                    .is_ok_and(|state| state.current_generation() == generation);
                if !current {
                    return;
                }
                if let Some(base) = &base {
                    keep_base(generation, base);
                }
                let model = ui.global::<EditorModel>();
                model.set_builder_probe_partners(to_i32(partners));
                model.set_builder_probe_tier(tier);
            });
        });
}

/// Sets up the callbacks of the four manual commands on `EditorModel`.
pub(in crate::gui::editor) fn setup_explore_command_callbacks(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    SERVICES.with(|cell| {
        *cell.borrow_mut() = Some(Services {
            state: Rc::clone(state),
            render_ctx: Arc::clone(render_ctx),
            preview_state: Arc::clone(preview_state),
            solid_last_solved: Arc::clone(solid_last_solved),
        });
    });
    let model = ui.global::<EditorModel>();
    let weak = ui.as_weak();
    model.on_builder_open({
        let weak = weak.clone();
        move |kind, tier| {
            if let (Some(ui), Some(command)) = (weak.upgrade(), Command::from_code(kind)) {
                start_open(&ui, command, tier, false);
            }
        }
    });
    model.on_builder_palette({
        let weak = weak.clone();
        move |kind, tier| {
            if let (Some(ui), Some(command)) = (weak.upgrade(), Command::from_code(kind)) {
                start_open(&ui, command, tier, true);
            }
        }
    });
    model.on_builder_update({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                start_update(&ui);
            }
        }
    });
    model.on_builder_apply({
        let weak = weak.clone();
        move || {
            if let Some(ui) = weak.upgrade() {
                apply_now(&ui);
            }
        }
    });
    model.on_builder_cancel({
        let weak = weak.clone();
        move || {
            if let (Some(ui), Some(services)) = (weak.upgrade(), services()) {
                close_session(&ui, &services, true);
            }
        }
    });
    model.on_builder_probe(move |tier| {
        if let Some(ui) = weak.upgrade() {
            start_probe(&ui, tier);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_round_trip_through_their_codes() {
        for command in [
            Command::Culet,
            Command::Break,
            Command::Split,
            Command::Merge,
        ] {
            assert_eq!(Command::from_code(command.code()), Some(command));
        }
        assert_eq!(Command::from_code(0), None);
        assert_eq!(Command::from_code(5), None);
    }

    #[test]
    fn only_split_and_merge_need_a_tier() {
        assert!(!Command::Culet.needs_tier());
        assert!(!Command::Break.needs_tier());
        assert!(Command::Split.needs_tier());
        assert!(Command::Merge.needs_tier());
    }

    #[test]
    fn titles_name_the_tier_once_it_is_known() {
        assert_eq!(Command::Split.title(Some("P1")), "Split P1");
        assert_eq!(Command::Split.title(None), "Split Tier");
        assert_eq!(Command::Merge.title(Some("P1")), "Merge P1 with");
        assert_eq!(Command::Culet.title(Some("P1")), "Add Culet Facets");
    }

    #[test]
    fn angles_are_plain_numbers_between_zero_and_ninety() {
        assert_eq!(read_angle(" 38.5 "), Some(38.5));
        assert_eq!(read_angle("0"), None);
        assert_eq!(read_angle("-40"), None);
        assert_eq!(read_angle("90"), None);
        assert_eq!(read_angle("41.5+0.3"), None);
        assert_eq!(read_angle("=P1-2"), None);
        assert_eq!(read_angle(""), None);
        assert_eq!(read_angle("nan"), None);
    }

    #[test]
    fn a_printed_minimum_is_rounded_up() {
        assert!((ceil_tenth(36.21) - 36.3).abs() < 1e-9);
        assert!((ceil_tenth(36.3) - 36.3).abs() < 1e-9);
    }

    #[test]
    fn teeth_print_without_noise() {
        assert_eq!(tooth_text(16.0), "16");
        assert_eq!(tooth_text(16.000_000_1), "16");
        assert_eq!(tooth_text(3.5), "3.50");
    }

    #[test]
    fn repeated_labels_get_their_numbers() {
        let labels = vec![
            "P1 corner".to_owned(),
            "P2 corner".to_owned(),
            "P1 corner".to_owned(),
        ];
        assert_eq!(
            make_unique(labels),
            vec!["P1 corner (1)", "P2 corner", "P1 corner (2)"]
        );
    }

    #[test]
    fn index_sets_compare_by_their_teeth() {
        assert!(same_teeth(&[0.0, 16.0, 32.0], &[32.0, 0.0, 16.0]));
        assert!(!same_teeth(&[0.0, 16.0], &[0.0, 17.0]));
        assert!(!same_teeth(&[0.0], &[0.0, 16.0]));
    }

    #[test]
    fn a_new_corner_keeps_the_choice_but_not_the_inputs() {
        let one = start_inputs("38.00".to_owned(), 1);
        let mut other = one.clone();
        other.meet = 2;
        assert!(one.same_choice(&other));
        other.angle_text = "39.00".to_owned();
        assert!(!one.same_choice(&other));
    }

    #[test]
    fn a_refusal_of_the_angle_is_marked_as_one() {
        assert!(Refusal::angle(ANGLE_NOT_A_NUMBER).on_angle);
        assert!(!Refusal::general(NO_TIER_TEXT).on_angle);
        assert!(!Refusal::general(NO_TIER_TEXT).not_applicable);
    }

    #[test]
    fn the_first_angle_of_a_blank_window_is_empty() {
        let inputs = start_inputs(String::new(), 1);
        let outcome = Outcome::blank(&inputs);
        assert_eq!(outcome.index_labels, [] as [String; 0]);
        assert!(!outcome.meets_enabled);
        assert!(matches!(outcome.verdict, Verdict::Refused(_)));
    }
}
