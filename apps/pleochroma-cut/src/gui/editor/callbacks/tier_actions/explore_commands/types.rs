//! The plain data of the four manual commands: the commands, the window's inputs, the lists it
//! chooses from, what a build says, and the words every part shares.

use std::sync::Arc;

use pleochroma_cut_core::{
    Design,
    explore::{BaseAnalysis, BuildRefusal, GateFailure, GateFailureKind, MoveFamily, Seed},
};
use pleochroma_editor::explore_view::text::refusal_sentence;

/// The window is not open.
pub(super) const STATUS_IDLE: i32 = 0;
/// The stone is being read; the first stone is not known yet.
pub(super) const STATUS_OPENING: i32 = 1;
/// The stone of the inputs can be cut; its ghost shows.
pub(super) const STATUS_READY: i32 = 2;
/// The inputs cannot be cut; the reason is shown.
pub(super) const STATUS_REFUSED: i32 = 3;
/// New inputs are being worked out.
pub(super) const STATUS_UPDATING: i32 = 4;

/// "Meet At" when the stone has no corner for the new facets.
pub(super) const NO_CORNER_PLACEHOLDER: &str = "No corner on the stone as cut";
/// "Meet At" when there is no stone to list corners of.
pub(super) const NO_MEET_PLACEHOLDER: &str = "No meet point to show";
/// Said under the angle field for text that is not an angle.
pub(super) const ANGLE_NOT_A_NUMBER: &str =
    "Type the angle in degrees, above 0\u{b0} and below 90\u{b0}.";
/// Said when the stone cannot be read at all.
pub(super) const UNREADABLE_TEXT: &str =
    "The design does not solve yet, so the stone cannot be read.";
/// Said when the design was edited while a window of a command was open.
pub(super) const STALE_TEXT: &str = "The design changed while this window was open. Open it again.";
/// Said when the editor state is borrowed by something else.
pub(super) const BUSY_TEXT: &str = "The editor is busy. Try again in a moment.";
/// Said by a command that needs a tier when none is selected.
pub(super) const NO_TIER_TEXT: &str = "Select a tier in the tier table first.";
/// Said by Split and Merge when the selected tier is a concave one.
pub(super) const CONCAVE_TIER_TEXT: &str = "A concave tier cannot be split or merged.";

/// The four commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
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
    /// The command of `PathBuilderModel.builder_kind`, `None` for 0 and unknown codes.
    pub(super) const fn from_code(code: i32) -> Option<Self> {
        match code {
            1 => Some(Self::Culet),
            2 => Some(Self::Break),
            3 => Some(Self::Split),
            4 => Some(Self::Merge),
            _ => None,
        }
    }

    /// The value of `PathBuilderModel.builder_kind` while this command's window is open.
    pub(super) const fn code(self) -> i32 {
        match self {
            Self::Culet => 1,
            Self::Break => 2,
            Self::Split => 3,
            Self::Merge => 4,
        }
    }

    /// The family the command's builder and gate run as.
    pub(super) const fn family(self) -> MoveFamily {
        match self {
            Self::Culet => MoveFamily::Culet,
            Self::Break => MoveFamily::BreakFacets,
            Self::Split => MoveFamily::Split,
            Self::Merge => MoveFamily::Merge,
        }
    }

    /// The word on the button that applies the command.
    pub(super) const fn button(self) -> &'static str {
        match self {
            Self::Culet | Self::Break => "Add",
            Self::Split => "Split",
            Self::Merge => "Merge",
        }
    }

    /// Whether the command acts on one tier of the table.
    pub(super) const fn needs_tier(self) -> bool {
        matches!(self, Self::Split | Self::Merge)
    }

    /// The window's title; `code` is the code of the tier it acts on, once known.
    pub(super) fn title(self, code: Option<&str>) -> String {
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
pub(super) struct Inputs {
    /// Position in the "Index Set" list.
    pub(super) index_set: usize,
    /// 0 pavilion, 1 crown (break facets).
    pub(super) side: usize,
    /// The tooth offset of a split, 1 to 3.
    pub(super) teeth: i32,
    /// The angle field, a magnitude in degrees from the horizontal.
    pub(super) angle_text: String,
    /// Position in the "Meet At" list.
    pub(super) meet: usize,
    /// Position in the merge partner list.
    pub(super) partner: usize,
}

impl Inputs {
    /// Whether `other` asks for the same stone, apart from which corner is picked.
    pub(super) fn same_choice(&self, other: &Self) -> bool {
        self.index_set == other.index_set
            && self.side == other.side
            && self.teeth == other.teeth
            && self.angle_text == other.angle_text
            && self.partner == other.partner
    }
}

/// The inputs a window starts with.
pub(super) const fn start_inputs(angle_text: String, teeth: i32) -> Inputs {
    Inputs {
        index_set: 0,
        side: 0,
        teeth,
        angle_text,
        meet: 0,
        partner: 0,
    }
}

/// The lists the window chooses from, fixed when it opens.
#[derive(Debug, Clone)]
pub(super) struct Choices {
    /// Index sets, per side (one side for culet facets, pavilion then crown for break facets).
    pub(super) sets: Vec<Vec<Vec<f64>>>,
    /// The "Index Set" labels, aligned with `sets`.
    pub(super) labels: Vec<Vec<String>>,
    /// The merge partners, as positions in the design, closest angle first.
    pub(super) partners: Vec<usize>,
}

impl Choices {
    /// No lists.
    pub(super) const fn none() -> Self {
        Self {
            sets: Vec::new(),
            labels: Vec::new(),
            partners: Vec::new(),
        }
    }

    /// The index set at position `at` on `side`.
    pub(super) fn set(&self, side: usize, at: usize) -> Option<&[f64]> {
        self.sets.get(side)?.get(at).map(Vec::as_slice)
    }
}

/// Why the inputs cannot be cut, in the words of the popover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Refusal {
    /// The sentence.
    pub(super) text: String,
    /// Whether it is about the angle field, which then shows it under itself and turns red.
    pub(super) on_angle: bool,
    /// Whether the command does not apply to this design or side at all.
    pub(super) not_applicable: bool,
}

impl Refusal {
    /// A reason about no field in particular.
    pub(super) fn general(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            on_angle: false,
            not_applicable: false,
        }
    }

    /// A reason about the angle field.
    pub(super) fn angle(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            on_angle: true,
            not_applicable: false,
        }
    }

    /// The popover's sentence for a refusal of a builder or of the gate.
    ///
    /// `design` is the design the refusal's tier positions refer to.
    pub(super) fn of(refusal: &BuildRefusal, design: &Design) -> Self {
        Self {
            text: refusal_sentence(refusal, design),
            on_angle: matches!(refusal, BuildRefusal::AngleNotAllowed),
            not_applicable: matches!(refusal, BuildRefusal::NotApplicable),
        }
    }

    /// The reason for a stone with no corner for the new facets: the gate's own words.
    pub(super) fn no_meet_point(design: &Design) -> Self {
        let gate = BuildRefusal::Gate(GateFailure::whole(GateFailureKind::MoreFloatingTiers));
        Self::of(&gate, design)
    }
}

/// A stone that can be cut, with the words of its undo step and its toast.
#[derive(Debug, Clone)]
pub(super) struct Ready {
    /// The design as the gate passed it.
    pub(super) design: Design,
    /// The words the history shows for the step.
    pub(super) history_label: String,
    /// The toast after the step.
    pub(super) done_text: String,
}

/// What the inputs come to.
#[derive(Debug, Clone)]
pub(super) enum Verdict {
    /// The stone can be cut.
    Ready(Box<Ready>),
    /// It cannot, and why.
    Refused(Refusal),
}

/// Everything a build of one set of inputs says to the window.
#[derive(Debug, Clone)]
pub(super) struct Outcome {
    /// The inputs the build was made for, with the corner that was chosen.
    pub(super) inputs: Inputs,
    /// Whether the window's index set and angle are to be replaced (the opening and a change of
    /// side); the user's own typing is never overwritten otherwise.
    pub(super) reset: bool,
    /// The "Index Set" labels.
    pub(super) index_labels: Vec<String>,
    /// The "Meet At" labels.
    pub(super) meets: Vec<String>,
    /// Whether "Meet At" can be used.
    pub(super) meets_enabled: bool,
    /// What "Meet At" reads while it cannot be used.
    pub(super) meets_placeholder: String,
    /// The line about what the command makes.
    pub(super) note: String,
    /// The hint after the angle field.
    pub(super) angle_hint: String,
    /// The verdict.
    pub(super) verdict: Verdict,
}

impl Outcome {
    /// An outcome for `inputs` that says nothing yet.
    pub(super) fn blank(inputs: &Inputs) -> Self {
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
    pub(super) fn refused(mut self, refusal: Refusal) -> Self {
        self.verdict = Verdict::Refused(refusal);
        self
    }
}

/// The words fixed when a window opens.
#[derive(Debug, Clone)]
pub(super) struct Statics {
    /// The title.
    pub(super) title: String,
    /// The first line.
    pub(super) intro: String,
    /// The merge partners, as "P3 · 44.40°".
    pub(super) partners: Vec<String>,
}

/// What opening a window found.
#[derive(Debug, Clone)]
pub(super) struct Opened {
    /// The fixed words.
    pub(super) statics: Statics,
    /// The lists.
    pub(super) choices: Choices,
    /// The inputs the window starts with.
    pub(super) inputs: Inputs,
}

/// A corner the builder can cut to.
#[derive(Debug, Clone)]
pub(super) struct Candidate {
    /// The "Meet At" label.
    pub(super) label: String,
    /// The built, ungated seed.
    pub(super) seed: Seed,
}

/// What `run_open` found when the stone could be read.
pub(super) struct Found {
    /// The analysis of the stone, kept for the next command.
    pub(super) base: Arc<BaseAnalysis>,
    /// The lists and the first inputs.
    pub(super) opened: Opened,
    /// The first build.
    pub(super) outcome: Outcome,
}

/// What `run_open` found.
pub(super) enum OpenResult {
    /// The design does not solve.
    Unreadable,
    /// The stone was read.
    Opened(Box<Found>),
}

/// What a worker needs to build new inputs.
pub(super) struct UpdateJob {
    /// The analysis of the open design.
    pub(super) base: Arc<BaseAnalysis>,
    /// The lists of the window.
    pub(super) choices: Arc<Choices>,
    /// The command.
    pub(super) command: Command,
    /// The tier of Split and Merge.
    pub(super) tier: usize,
    /// The inputs asked for.
    pub(super) wanted: Inputs,
    /// The inputs of the build before.
    pub(super) previous: Inputs,
}

/// A list position or count as the `int` of a Slint property.
pub(super) fn to_i32(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// A list position from the model, 0 for a negative one.
pub(super) fn to_usize(value: i32) -> usize {
    usize::try_from(value).unwrap_or(0)
}
