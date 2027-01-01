//! What completes a guide step, judged from STATE.
//!
//! A [`Goal`] is plain data and [`goal_met`] is a pure function of it and a
//! [`GoalContext`] (the design as it is now, the editor's solve verdict, the UI events
//! since the step began, the current UI reports, the material). It never looks
//! at which button was clicked, so every route to a goal counts (quick add, inline edit,
//! undo/redo, auto-solve), and a failed validation, which never changes the design, can
//! never advance a step.

use super::{
    ANGLE_TOLERANCE_DEG, GuideFacts, InspectorTab, UiFact,
    perform::{tier_is_called, tier_position},
    rebuilt, same_index_set, valid_girdle_width, valid_view_mode,
};
use crate::depth_rule::{DepthSource, depth_source};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Design, design::ConcaveTier};

/// How a tier's "Meets" setting is stated in the tier form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeetKind {
    /// The "Vertex" segment: the tier closes against whatever vertex the solver finds.
    Unspecified,
    /// The "Facets" segment: the tier closes against the facets it names.
    Named,
    /// The "Scale" segment: a fixed depth stated as an exact scale value.
    ExactScale,
    /// A millimeter or ratio target: the Depth, Girdle, Table or Center segment.
    Target,
}

impl MeetKind {
    /// The kind of tier `index` in `design`; `None` for an index past the end.
    ///
    /// A tier whose depth is fixed by a target reads [`Self::Target`], never
    /// [`Self::ExactScale`], whatever meet constraint the tier stores beside the target.
    #[must_use]
    pub fn of_tier(design: &Design, index: usize) -> Option<Self> {
        let tier = design.tiers.get(index)?;
        Some(match depth_source(design, index)? {
            DepthSource::Target(_) => Self::Target,
            DepthSource::Depth(_) => Self::ExactScale,
            DepthSource::Meet => Self::of_constraint(&tier.constraint),
        })
    }

    /// The kind of a tier's stored [`MeetConstraint`], read when no target or scale fixes
    /// its depth.
    const fn of_constraint(constraint: &MeetConstraint) -> Self {
        match constraint {
            MeetConstraint::MeetExisting => Self::Unspecified,
            MeetConstraint::MeetNamed(_) => Self::Named,
            MeetConstraint::ScaleReference(_) => Self::ExactScale,
        }
    }

    /// The kind's full name: the accessible label of its segment in the tier form.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unspecified => "Unspecified Vertex",
            Self::Named => "Named Facet(s)",
            Self::ExactScale => "Exact Scale Value",
            Self::Target => "Target (Depth, Girdle, Table or Center)",
        }
    }

    /// The text of the segment the tier form shows for the kind.
    ///
    /// `Vertex`, `Facets` or `Scale`. A target is set on the Depth, Girdle, Table or Center
    /// segment, which this kind does not tell apart; it reads `Target`.
    #[must_use]
    pub const fn segment(self) -> &'static str {
        match self {
            Self::Unspecified => "Vertex",
            Self::Named => "Facets",
            Self::ExactScale => "Scale",
            Self::Target => "Target",
        }
    }

    /// The label of the field that takes the kind's value in the tier form.
    ///
    /// `Facet Names` for a named meet, `Scale Value` for an exact scale value. `None` for a
    /// vertex, which takes no value, and for a target, whose field depends on its segment.
    #[must_use]
    pub const fn value_field(self) -> Option<&'static str> {
        match self {
            Self::Unspecified | Self::Target => None,
            Self::Named => Some("Facet Names"),
            Self::ExactScale => Some("Scale Value"),
        }
    }
}

/// What a guide step waits for.
#[derive(Clone, Debug)]
pub enum Goal {
    /// Nothing: a reading step that advances only through its Next button.
    Manual,
    /// A UI event with this name was reported since the step began (see
    /// [`super::EVENTS`] and the desktop's `GuideModel.event`).
    Event(String),
    /// A tier called `name` exists at `angle_deg` (within `tol_deg`), and, when stated,
    /// with exactly these index positions (an empty list means "leave Indices blank")
    /// and this kind of "Meets" setting.
    ///
    /// `angle_deg` names a side of zero too: `-0.0` is the culet and `+0.0` the table, so a
    /// table does not match a culet goal.
    TierMatches {
        /// The tier's name; case and surrounding spaces do not matter.
        name: String,
        /// The angle the step asks for.
        angle_deg: f64,
        /// How far the tier's angle may sit from `angle_deg`.
        tol_deg: f64,
        /// The index positions the tier must have, compared as gear positions;
        /// `None` accepts any.
        indices: Option<Vec<f64>>,
        /// The "Meets" kind the tier must have; `None` accepts any.
        constraint_kind: Option<MeetKind>,
    },
    /// Some tier is called `name` (case and surrounding spaces do not matter).
    TierExists(String),
    /// The design has at least this many tiers.
    TierCountAtLeast(usize),
    /// The design's material is this one (case does not matter).
    Material(String),
    /// The design solved to a closed solid (and has at least one tier).
    SolvedClosed,
    /// The design has a positive, finite girdle width from the yield inputs.
    YieldApplied,
    /// The Solid viewport is in this view mode: 0 Solid, 1 Path-Traced, 2 Solid and Path-Traced,
    /// 3 Diagram, 4 Ray-Traced, 5 Solid and Ray-Traced.
    ViewMode(i32),
    /// The inspector shows this tab.
    InspectorTab(InspectorTab),
    /// The UI currently reports this setting.
    Ui(UiFact),
    /// The design is a fresh start for a rebuild: no tiers yet (flat or concave) and this
    /// gear, symmetry and mirror setting.
    FreshDesign {
        /// The index gear's tooth count (its magnitude; the sign is ignored).
        gear_teeth: u32,
        /// The symmetry order.
        symmetry_order: u32,
        /// Whether the schedule carries mirror symmetry.
        mirror: bool,
    },
    /// The design's gear index offset is this many teeth (within 1e-9).
    GearIndexOffset(f64),
    /// The tier called `tier` has this cheater offset in degrees, within 1e-9; a tier without
    /// an offset has zero.
    CheaterOffset {
        /// The tier's name; case and surrounding spaces do not matter.
        tier: String,
        /// The cheater offset the step asks for, in degrees.
        offset_deg: f64,
    },
    /// A concave tier matches `tier` by content: its name ignoring ASCII case, tool, motion
    /// and angle (within `tol_deg` and on the same side of zero), its index positions, turn,
    /// displacement, D/W and tool angle within 1e-6, and its trimmed instructions.
    ConcaveTierMatches {
        /// The concave tier the lesson teaches, with the name it gives it.
        tier: Box<ConcaveTier>,
        /// How far the tier's angle may sit from the taught one, in degrees.
        tol_deg: f64,
    },
    /// The design is `target` rebuilt: the same gear, symmetry, mirror and gear index
    /// offset, every target tier cut with its name, its angle (within `angle_tol_deg`), its
    /// index positions and its cheater offset (within 1e-9), every target concave tier
    /// matched by content, whatever "Meets" settings the learner chose. When `target_masts`
    /// is not empty the design must also have solved to a closed solid whose masts agree
    /// with `target_masts` (parallel to `target.tiers`) within the fraction `mast_rel_tol`.
    /// The masts come from the UI's own solve ([`GoalContext::solved_masts`]); this goal
    /// never solves, so a design that has not been solved yet is not a match yet.
    DesignRebuilt {
        /// The design to rebuild.
        target: Box<Design>,
        /// How far a tier's angle may sit from the target's, in degrees.
        angle_tol_deg: f64,
        /// How far a solved mast may sit from the target's, as a fraction of it.
        mast_rel_tol: f64,
        /// The target's solved masts, or empty to compare only the cut.
        target_masts: Vec<f64>,
    },
    /// A predicate over the whole [`GoalContext`], for a state no other goal can state (a
    /// tier's note, a relation between two tiers, how many tiers are selected). `label`
    /// says in a few words what the predicate checks, for the guide's own tests; `test` is
    /// a plain function (no captured state), so the goal stays cheap to clone and compare.
    Check {
        /// What the predicate checks, in a few words (never empty).
        label: &'static str,
        /// Whether the state holds.
        test: fn(&GoalContext<'_>) -> bool,
    },
    /// Every goal in the list is met. An empty list is met vacuously.
    All(Vec<Self>),
    /// At least one goal in the list is met. An empty list is never met.
    Any(Vec<Self>),
}

impl Goal {
    /// Requests the inspector tab at a UI model index.
    ///
    /// # Errors
    ///
    /// Returns an error if no tab has this index.
    pub fn inspector_tab(tab: i32) -> Result<Self, String> {
        InspectorTab::try_from(tab).map(Self::InspectorTab)
    }

    /// A [`Goal::TierMatches`] for tier `name` at `angle_deg` that accepts any indices and
    /// any "Meets" setting; narrow it with [`Self::with_indices`] and [`Self::with_meet`].
    #[must_use]
    pub fn tier(name: impl Into<String>, angle_deg: f64) -> Self {
        Self::TierMatches {
            name: name.into(),
            angle_deg,
            tol_deg: ANGLE_TOLERANCE_DEG,
            indices: None,
            constraint_kind: None,
        }
    }

    /// Requires the index positions `wanted` on a [`Goal::TierMatches`]; any other goal is
    /// returned unchanged.
    #[must_use]
    pub fn with_indices(self, wanted: &[f64]) -> Self {
        match self {
            Self::TierMatches {
                name,
                angle_deg,
                tol_deg,
                constraint_kind,
                ..
            } => Self::TierMatches {
                name,
                angle_deg,
                tol_deg,
                indices: Some(wanted.to_vec()),
                constraint_kind,
            },
            other => other,
        }
    }

    /// Requires the "Meets" kind `kind` on a [`Goal::TierMatches`]; any other goal is
    /// returned unchanged.
    #[must_use]
    pub fn with_meet(self, kind: MeetKind) -> Self {
        match self {
            Self::TierMatches {
                name,
                angle_deg,
                tol_deg,
                indices,
                ..
            } => Self::TierMatches {
                name,
                angle_deg,
                tol_deg,
                indices,
                constraint_kind: Some(kind),
            },
            other => other,
        }
    }

    /// Whether this is the reading-step goal.
    #[must_use]
    pub const fn is_manual(&self) -> bool {
        matches!(self, Self::Manual)
    }

    /// Whether a UI should recheck the goal as reports change. Current settings can
    /// change independently of the design, and solved depths ([`Self::wants_solved_masts`])
    /// can arrive after the design check.
    #[must_use]
    pub fn watches_ui(&self) -> bool {
        match self {
            Self::ViewMode(_) | Self::InspectorTab(_) | Self::Ui(_) => true,
            Self::DesignRebuilt { target_masts, .. } => !target_masts.is_empty(),
            Self::All(goals) | Self::Any(goals) => goals.iter().any(Self::watches_ui),
            _ => false,
        }
    }

    /// Whether the goal waits for a Solid viewport mode other than Solid itself: a step that
    /// waits for a traced or diagram view starts from Solid. A step whose goal is Solid
    /// (`ViewMode(0)`) needs no staging and is played from wherever the learner is.
    #[must_use]
    pub fn reads_view_mode(&self) -> bool {
        match self {
            Self::ViewMode(mode) => *mode != 0,
            Self::All(goals) | Self::Any(goals) => goals.iter().any(Self::reads_view_mode),
            _ => false,
        }
    }

    /// Whether the goal waits for an inspector tab. The stage of such a step names the tab it
    /// starts from, so a program must not ask for that tab while the step is open.
    #[must_use]
    pub fn reads_inspector_tab(&self) -> bool {
        match self {
            Self::InspectorTab(_) => true,
            Self::All(goals) | Self::Any(goals) => goals.iter().any(Self::reads_inspector_tab),
            _ => false,
        }
    }

    /// Whether judging the goal needs the design's solved masts
    /// ([`GoalContext::solved_masts`]), which a UI then supplies from its own cached solve
    /// instead of leaving the goal to wait.
    #[must_use]
    pub fn wants_solved_masts(&self) -> bool {
        match self {
            Self::DesignRebuilt { target_masts, .. } => !target_masts.is_empty(),
            Self::All(goals) | Self::Any(goals) => goals.iter().any(Self::wants_solved_masts),
            _ => false,
        }
    }

    /// Every event name the goal waits for.
    #[must_use]
    pub fn events(&self) -> Vec<&str> {
        match self {
            Self::Event(name) => vec![name.as_str()],
            Self::All(goals) | Self::Any(goals) => goals.iter().flat_map(Self::events).collect(),
            _ => Vec::new(),
        }
    }

    /// The first thing wrong with the goal, or `None` when it can be met.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        self.problem_at(true)
    }

    fn problem_at(&self, top_level: bool) -> Option<String> {
        match self {
            Self::Manual if !top_level => {
                Some("a reading step cannot sit inside All or Any".into())
            }
            Self::Manual
            | Self::SolvedClosed
            | Self::YieldApplied
            | Self::InspectorTab(_)
            | Self::Ui(_) => None,
            Self::Event(name) => {
                (!super::EVENTS.contains(&name.as_str())).then(|| format!("unknown event {name:?}"))
            }
            Self::TierMatches {
                name,
                angle_deg,
                tol_deg,
                ..
            } => {
                if name.trim().is_empty() {
                    Some("a tier goal needs a tier name".into())
                } else if !angle_deg.is_finite() || !tol_deg.is_finite() || *tol_deg < 0.0 {
                    Some(format!(
                        "tier {name:?} has an angle or tolerance that is not a number"
                    ))
                } else {
                    None
                }
            }
            Self::TierExists(name) | Self::Material(name) => name
                .trim()
                .is_empty()
                .then(|| "a goal needs a non-empty name".into()),
            Self::TierCountAtLeast(count) => {
                (*count == 0).then(|| "a tier count of zero is always met".into())
            }
            Self::ViewMode(mode) => {
                (!valid_view_mode(*mode)).then(|| format!("view mode {mode} does not exist"))
            }
            Self::FreshDesign {
                gear_teeth,
                symmetry_order,
                ..
            } => (*gear_teeth == 0 || *symmetry_order == 0)
                .then(|| "a fresh design needs a gear and a symmetry order".into()),
            Self::GearIndexOffset(offset) => {
                (!offset.is_finite()).then(|| "the index offset is not a number".to_owned())
            }
            Self::CheaterOffset { tier, offset_deg } => {
                if tier.trim().is_empty() {
                    Some("a cheater offset goal needs a tier name".into())
                } else if !offset_deg.is_finite() {
                    Some(format!(
                        "tier {tier:?} has a cheater offset that is not a number"
                    ))
                } else {
                    None
                }
            }
            Self::ConcaveTierMatches { tier, tol_deg } => {
                let values_finite = tier.angle_deg.is_finite()
                    && tier.indices.iter().all(|index| index.is_finite())
                    && tier.tool_azimuth_deg.is_finite()
                    && tier.displacement.iter().all(|value| value.is_finite())
                    && tier.diameter_ratio.is_finite()
                    && tier.tool_angle_deg.is_none_or(f64::is_finite);
                if tier.name.trim().is_empty() {
                    Some("a concave tier goal needs a tier name".into())
                } else if !tol_deg.is_finite() || *tol_deg < 0.0 || !values_finite {
                    Some(format!(
                        "concave tier {:?} has a value or tolerance that is not a number",
                        tier.name
                    ))
                } else {
                    None
                }
            }
            Self::DesignRebuilt {
                target,
                angle_tol_deg,
                mast_rel_tol,
                target_masts,
            } => rebuilt::problem(target, *angle_tol_deg, *mast_rel_tol, target_masts),
            Self::Check { label, .. } => label
                .trim()
                .is_empty()
                .then(|| "a check goal needs a label".into()),
            Self::All(goals) | Self::Any(goals) => {
                if goals.is_empty() {
                    return Some("All and Any need at least one goal".into());
                }
                goals.iter().find_map(|goal| goal.problem_at(false))
            }
        }
    }
}

/// A numeric report overrides just its own setting. An invalid index clears it,
/// even if the snapshot contains a value.
#[derive(Clone, Copy, Debug)]
enum Report<T> {
    FromFacts,
    Explicit(Option<T>),
}

impl<T: Copy> Report<T> {
    const fn resolve(self, from_facts: Option<T>) -> Option<T> {
        match self {
            Self::FromFacts => from_facts,
            Self::Explicit(value) => value,
        }
    }
}

/// What a UI knows about the editor when it asks whether a goal is met.
#[derive(Clone, Copy, Debug)]
pub struct GoalContext<'a> {
    /// The design as it is now.
    pub design: &'a Design,
    /// The editor's own solve verdict is "solved" and not a problem.
    pub solved_closed: bool,
    /// The UI events reported since the current step began.
    pub events: &'a [String],
    facts: &'a GuideFacts,
    view_mode: Report<i32>,
    inspector_tab: Report<InspectorTab>,
    /// The material the user sees applied, when that is not simply the design's own.
    pub material: Option<&'a str>,
    /// The solved masts of `design`, parallel to its tiers, if the UI has them. A goal that
    /// needs them is not met without them: no goal solves the design itself.
    pub solved_masts: Option<&'a [f64]>,
}

impl<'a> GoalContext<'a> {
    /// A context holding only the design: nothing solved, no events, no UI state.
    #[must_use]
    pub const fn new(design: &'a Design) -> Self {
        Self {
            design,
            solved_closed: false,
            events: &[],
            facts: &GuideFacts::UNKNOWN,
            view_mode: Report::FromFacts,
            inspector_tab: Report::FromFacts,
            material: None,
            solved_masts: None,
        }
    }

    /// Sets the solve verdict.
    #[must_use]
    pub const fn solved_closed(mut self, solved_closed: bool) -> Self {
        self.solved_closed = solved_closed;
        self
    }

    /// Sets the events since the step began.
    #[must_use]
    pub const fn events(mut self, events: &'a [String]) -> Self {
        self.events = events;
        self
    }

    /// Borrows current UI reports. Explicit numeric reports take precedence for
    /// their own setting in either builder order.
    #[must_use]
    pub const fn facts(mut self, reports: &'a GuideFacts) -> Self {
        self.facts = reports;
        self
    }

    /// Whether exactly the two named tiers are ticked in the current design.
    #[must_use]
    pub fn selected_pair(&self, first: &str, second: &str) -> bool {
        let Some(rows) = &self.facts.multi_selected else {
            return false;
        };
        let [Some(a), Some(b)] = [first, second].map(|name| tier_position(self.design, name))
        else {
            return false;
        };
        a != b && rows.len() == 2 && rows.contains(&a) && rows.contains(&b)
    }

    /// Reports the view mode. An invalid number clears the report.
    #[must_use]
    pub const fn view_mode(mut self, mode: i32) -> Self {
        self.view_mode = Report::Explicit(Some(mode));
        self
    }

    /// Reports the inspector tab. An invalid index clears the report.
    #[must_use]
    pub const fn inspector_tab(mut self, tab: i32) -> Self {
        self.inspector_tab = Report::Explicit(InspectorTab::from_index(tab));
        self
    }

    /// The reported view mode, if valid.
    #[must_use]
    pub fn reported_view_mode(&self) -> Option<i32> {
        self.view_mode
            .resolve(self.facts.view_mode)
            .filter(|&mode| valid_view_mode(mode))
    }

    /// The reported inspector tab, if known.
    #[must_use]
    pub const fn reported_inspector_tab(&self) -> Option<InspectorTab> {
        self.inspector_tab.resolve(self.facts.inspector_tab)
    }

    /// Sets the material the user sees applied.
    #[must_use]
    pub const fn material(mut self, name: &'a str) -> Self {
        self.material = Some(name);
        self
    }

    /// Sets the solved masts of the design.
    #[must_use]
    pub const fn solved_masts(mut self, masts: &'a [f64]) -> Self {
        self.solved_masts = Some(masts);
        self
    }
}

/// Whether `goal` is met in `ctx`. A [`Goal::Manual`] is never met from state.
#[must_use]
pub fn goal_met(goal: &Goal, ctx: &GoalContext<'_>) -> bool {
    match goal {
        Goal::Manual => false,
        Goal::Event(name) => ctx.events.iter().any(|event| event == name),
        Goal::TierMatches {
            name,
            angle_deg,
            tol_deg,
            indices,
            constraint_kind,
        } => {
            let gear = f64::from(ctx.design.meta.gear_teeth_abs());
            ctx.design.tiers.iter().enumerate().any(|(at, tier)| {
                tier_is_called(tier, name)
                    && (tier.angle_deg - angle_deg).abs() <= *tol_deg
                    && rebuilt::same_zero_side(tier.angle_deg, *angle_deg)
                    && indices
                        .as_deref()
                        .is_none_or(|wanted| same_index_set(&tier.indices, wanted, gear))
                    && constraint_kind
                        .is_none_or(|kind| MeetKind::of_tier(ctx.design, at) == Some(kind))
            })
        }
        Goal::TierExists(name) => tier_position(ctx.design, name).is_some(),
        Goal::TierCountAtLeast(count) => ctx.design.tiers.len() >= *count,
        Goal::Material(name) => ctx
            .material
            .or(ctx.design.material.name.as_deref())
            .is_some_and(|current| current.trim().eq_ignore_ascii_case(name.trim())),
        // A zero-tier design "solves" to its bare preform -- not the stone a step asks for.
        Goal::SolvedClosed => ctx.solved_closed && !ctx.design.tiers.is_empty(),
        Goal::YieldApplied => ctx
            .design
            .girdle_diameter_mm
            .is_some_and(valid_girdle_width),
        Goal::ViewMode(mode) => ctx.reported_view_mode() == Some(*mode),
        Goal::InspectorTab(tab) => ctx.reported_inspector_tab() == Some(*tab),
        Goal::Ui(fact) => fact.holds(ctx.facts),
        Goal::FreshDesign {
            gear_teeth,
            symmetry_order,
            mirror,
        } => {
            let design = ctx.design;
            design.tiers.is_empty()
                && design.concave_tiers.is_empty()
                && design.meta.gear_teeth_abs() == *gear_teeth
                && design.meta.symmetry_order == *symmetry_order
                && design.meta.mirror == *mirror
        }
        Goal::GearIndexOffset(wanted) => {
            (ctx.design.meta.gear_index_offset - wanted).abs() <= rebuilt::SETTING_TOLERANCE
        }
        Goal::CheaterOffset { tier, offset_deg } => {
            tier_position(ctx.design, tier).is_some_and(|at| {
                (ctx.design.cheater_offset_deg(at).unwrap_or(0.0) - offset_deg).abs()
                    <= rebuilt::SETTING_TOLERANCE
            })
        }
        Goal::ConcaveTierMatches { tier, tol_deg } => {
            let gear = f64::from(ctx.design.meta.gear_teeth_abs());
            ctx.design
                .concave_tiers
                .iter()
                .any(|cut| rebuilt::same_concave(cut, tier, gear, *tol_deg))
        }
        Goal::DesignRebuilt {
            target,
            angle_tol_deg,
            mast_rel_tol,
            target_masts,
        } => rebuilt::met(ctx, target, *angle_tol_deg, *mast_rel_tol, target_masts),
        Goal::Check { test, .. } => test(ctx),
        Goal::All(goals) => goals.iter().all(|goal| goal_met(goal, ctx)),
        Goal::Any(goals) => goals.iter().any(|goal| goal_met(goal, ctx)),
    }
}

/// Whether the flat tier called `name` (case and surrounding spaces do not matter) is cut to a
/// picked meet corner: `design` holds an entry in its meet picks for that tier.
///
/// A lesson's [`Goal::Check`] wraps this for the one tier it teaches. A name no tier has is
/// never met.
#[must_use]
pub fn tier_has_meet_pick(design: &Design, name: &str) -> bool {
    tier_position(design, name).is_some_and(|at| design.tier_meet_pick(at).is_some())
}
