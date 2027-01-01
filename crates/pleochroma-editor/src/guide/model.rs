//! The data model of a guided tutorial: a [`Guide`] is a list of [`GuideStep`]s, each
//! with a [`Goal`] that the editor judges from STATE (see [`super::goal_met`]).
//!
//! A tutorial is plain data. For a built-in lesson, define each step in a named function
//! with [`GuideStep::new`] and its builders. Call those functions in lesson order in the
//! array passed to [`Guide::with_steps`]. Use [`Guide::step`] to append a single step.
//!
//! Write control names as `[[Add This Tier]]` in the intro, actions, check, why and
//! waiting text. Keep titles and summaries free of marks. Builders store plain text
//! for display and retain the control ranges for validation. Use [`GuideText::literal`]
//! for design data and [`GuideStep::set_text`] for subsequent changes to labeled fields.
//!
//! The worked example ([`super::worked_example_guide`]) is built from the static
//! [`super::STEPS`] the web app shares. Guides can also be generated at run time (see
//! [`super::GuideCatalog::add_generated`]).

mod fields;
#[cfg(test)]
mod label_tests;

pub use fields::StepField;
use fields::StepLabels;

use super::{
    MANUAL,
    goal::Goal,
    label::{GuideText, Labels, PLAIN},
    perform::Perform,
    steps::{ALL_GROUPS, Group},
};

/// Which section of the tutorial browser a guide is listed under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GuideCategory {
    /// First steps: the tour, the worked example, the manual and the glossary.
    GettingStarted,
    /// Adding and editing tiers: the form, the table, shorthands and notes.
    Tiers,
    /// Arranging tiers: duplicating, moving, deleting, selecting, step ladders and mirroring.
    ArrangingTiers,
    /// The advanced tier tools: meets, pins, relations, arithmetic, cheaters and concave tiers.
    AdvancedTiers,
    /// Solving a design and reading the result: status, verdict, preform and yield.
    Solving,
    /// Deep Solve, Optimize, Retarget, the sweeps, trials and tuning by hand.
    Optimizing,
    /// The History panel, variants, the Baseline and Compare, and Edit as Text.
    History,
    /// Materials, the stone's effects and color patterns.
    Materials,
    /// Working in the viewport: picking, the diagram, the Cut slider, drag handles and Slice.
    Viewport,
    /// The traced picture, lighting, the optical diagnostics and render jobs.
    Rendering,
    /// Saving and opening designs, cutting mode and the exports.
    Output,
    /// The library: importing, searching, filtering and loading designs.
    Library,
    /// The rough planner and the rough's color.
    RoughPlanning,
    /// The program itself: preferences, the command palette and the keyboard.
    App,
    /// Generated lessons that rebuild a library design from scratch.
    BuildThisDesign,
}

impl GuideCategory {
    /// Every category, in the order the browser lists them: a learning path from the first
    /// steps to the program's own settings, with the generated lessons last.
    pub const ALL: [Self; 15] = [
        Self::GettingStarted,
        Self::Tiers,
        Self::ArrangingTiers,
        Self::AdvancedTiers,
        Self::Solving,
        Self::Optimizing,
        Self::History,
        Self::Materials,
        Self::Viewport,
        Self::Rendering,
        Self::Output,
        Self::Library,
        Self::RoughPlanning,
        Self::App,
        Self::BuildThisDesign,
    ];

    /// The heading the browser shows.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::GettingStarted => "Getting Started",
            Self::Tiers => "Adding and Editing Tiers",
            Self::ArrangingTiers => "Arranging and Repeating Tiers",
            Self::AdvancedTiers => "Meets, Relations and Concave Tiers",
            Self::Solving => "Solving and Checking",
            Self::Optimizing => "Improving a Design",
            Self::History => "History, Variants and Comparing",
            Self::Materials => "Materials and Color",
            Self::Viewport => "Working in the Viewport",
            Self::Rendering => "Rendering and Lighting",
            Self::Output => "Saving, Cutting and Exporting",
            Self::Library => "The Library",
            Self::RoughPlanning => "Planning from the Rough",
            Self::App => "The App and Preferences",
            Self::BuildThisDesign => "Built from the Library",
        }
    }
}

/// The program a guide is shown in.
///
/// The catalogue holds one set of lessons, written for the desktop. The browser build shows the
/// same lessons through a per-lesson overlay of its own wording (see [`Guide::for_platform`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    /// The desktop program: the catalogue's lessons exactly as written.
    Desktop,
    /// The browser build: the catalogue's lessons with the web overlay applied.
    Web,
}

/// What the editor holds when a guide begins, and what starting it has to arrange first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartingState {
    /// Start with whatever is open, even nothing: the guide does not need a design.
    CurrentDesign,
    /// Start with whatever is open, and refuse to start (with a reason) when nothing is.
    RequiresOpenDesign,
    /// Start from a new, empty design (96 teeth, 8-fold, mirror on), asking to save the
    /// current design first when it has unsaved changes.
    NewEmpty,
    /// Start from the template gallery's card with this index (`1` is the first template;
    /// `0` is the Empty card, the same as [`Self::NewEmpty`]), with the same save guard. The
    /// design is cut from the template's own rough (`lesson_start_spec`).
    Template(usize),
}

/// One step of a guide: the text the panel shows, what the step waits for, and which
/// controls stay usable meanwhile.
///
/// The public strings and [`Self::for_screen`] are plain display text. In builders
/// and [`Self::set_text`], mark each control as `[[Compare...]]`, matching its case
/// and punctuation exactly. Use [`GuideText::literal`] for externally supplied names.
#[derive(Clone, Debug)]
pub struct GuideStep {
    /// Plain heading. Control marks are forbidden in titles.
    pub title: String,
    /// Plain context sentence. Author controls in the intro passed to [`Self::new`].
    pub intro: String,
    /// Plain numbered lines. Author each line separately with [`Self::actions()`].
    pub actions: Vec<String>,
    /// Plain "Look for" text. Author names with [`Self::check()`]. Empty hides the line.
    pub check: String,
    /// Plain explanation. Author names with [`Self::why()`]. Empty hides the line.
    pub why: String,
    /// Plain "Waiting for" text from [`Self::goal()`]. Empty on a reading step.
    pub waiting: String,
    /// The control outlined while this step is current, or `""` for none. One of
    /// [`super::HIGHLIGHT_TARGETS`].
    pub highlight_target: String,
    /// What completes the step.
    pub goal: Goal,
    /// The groups of controls that stay usable; every other group is locked.
    pub allow: Vec<Group>,
    /// What the Next button does while the step is unfinished: the step's action, done for the
    /// learner through the editor's own paths. `None` on a reading step and on a step that
    /// cannot be done automatically, which keeps its Skip step button. Built-in guides get
    /// theirs when `static_guides` builds the catalogue (`perform::attach_performs`); a
    /// generated guide brings its own.
    pub perform: Option<Perform>,
    labels: StepLabels,
}

impl GuideStep {
    /// A reading step: `title` and one sentence of `intro`, completed by the Next button,
    /// locking nothing. Add the rest with the builder calls.
    #[must_use]
    pub fn new(title: impl Into<GuideText>, intro: impl Into<GuideText>) -> Self {
        let (title, title_labels) = Labels::split(title);
        let (intro, intro_labels) = Labels::split(intro);
        Self {
            title,
            intro,
            labels: StepLabels {
                title: title_labels,
                intro: intro_labels,
                ..StepLabels::default()
            },
            actions: Vec::new(),
            check: String::new(),
            why: String::new(),
            waiting: String::new(),
            highlight_target: String::new(),
            goal: Goal::Manual,
            allow: ALL_GROUPS.to_vec(),
            perform: None,
        }
    }

    /// Sets the numbered action lines.
    #[must_use]
    pub fn actions<I, S>(mut self, actions: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<GuideText>,
    {
        (self.actions, self.labels.actions) = actions.into_iter().map(Labels::split).unzip();
        self
    }

    /// Sets the "Look for" line.
    #[must_use]
    pub fn check(mut self, check: impl Into<GuideText>) -> Self {
        (self.check, self.labels.check) = Labels::split(check);
        self
    }

    /// Sets the explanation shown small under the step.
    #[must_use]
    pub fn why(mut self, why: impl Into<GuideText>) -> Self {
        (self.why, self.labels.why) = Labels::split(why);
        self
    }

    /// Sets what the step waits for and the "Waiting for: ..." text that says so. A step
    /// with a goal other than [`Goal::Manual`] needs both.
    #[must_use]
    pub fn goal(mut self, goal: Goal, waiting: impl Into<GuideText>) -> Self {
        self.goal = goal;
        (self.waiting, self.labels.waiting) = Labels::split(waiting);
        self
    }

    /// Outlines the control named `target` while the step is current.
    #[must_use]
    pub fn highlight(mut self, target: impl Into<String>) -> Self {
        self.highlight_target = target.into();
        self
    }

    /// Locks every group of controls except `allow`.
    #[must_use]
    pub fn allow(mut self, allow: &[Group]) -> Self {
        self.allow = allow.to_vec();
        self
    }

    /// Sets what the Next button does on this step while it is unfinished (see
    /// [`Self::perform`]). A step needs this only when neither its goal nor the catalogue's
    /// recipe table implies one.
    #[must_use]
    pub fn perform(mut self, perform: Perform) -> Self {
        self.perform = Some(perform);
        self
    }

    /// Whether the step advances only through its Next button.
    #[must_use]
    pub const fn is_manual(&self) -> bool {
        self.goal.is_manual()
    }

    /// Whether Next can do this step for the learner.
    #[must_use]
    pub const fn can_perform(&self) -> bool {
        self.perform.is_some()
    }

    /// The key a UI reports (through `GuideModel.notify`) when step number `index` of its
    /// guide is done: [`MANUAL`] for a reading step, which never completes that way, and a
    /// key naming the step otherwise. Only the current step's own key counts.
    #[must_use]
    pub fn completion_key(&self, index: usize) -> String {
        if self.is_manual() {
            MANUAL.to_owned()
        } else {
            format!("goal:{index}")
        }
    }
}

/// One tutorial: a titled, categorised list of steps and the state it starts from.
#[derive(Clone, Debug)]
pub struct Guide {
    /// A stable id: lower-case words joined by hyphens. Progress is saved under it, so it
    /// must not change once a guide has shipped.
    pub id: String,
    /// The name the browser and the panel show.
    pub title: String,
    /// One line saying what the tutorial teaches.
    pub summary: String,
    /// The browser section it is listed under.
    pub category: GuideCategory,
    /// What the editor must hold before the first step.
    pub starting_state: StartingState,
    /// The steps, in order.
    pub steps: Vec<GuideStep>,
    title_labels: Labels,
    summary_labels: Labels,
}

impl Guide {
    /// An empty guide that starts from the current design.
    ///
    /// Add steps with [`Self::step`] or [`Self::with_steps`].
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        title: impl Into<GuideText>,
        summary: impl Into<GuideText>,
        category: GuideCategory,
    ) -> Self {
        let (title, title_labels) = Labels::split(title);
        let (summary, summary_labels) = Labels::split(summary);
        Self {
            id: id.into(),
            title,
            summary,
            title_labels,
            summary_labels,
            category,
            starting_state: StartingState::CurrentDesign,
            steps: Vec::new(),
        }
    }

    /// Sets the state the guide starts from.
    #[must_use]
    pub const fn starting(mut self, state: StartingState) -> Self {
        self.starting_state = state;
        self
    }

    /// Appends a step.
    #[must_use]
    pub fn step(mut self, step: GuideStep) -> Self {
        self.steps.push(step);
        self
    }

    /// Appends steps in the order they are yielded.
    #[must_use]
    pub fn with_steps(mut self, steps: impl IntoIterator<Item = GuideStep>) -> Self {
        self.steps.extend(steps);
        self
    }

    /// The first thing wrong with this guide, or `None` when it is fit to run.
    ///
    /// Checked for every built-in guide by the tests and for every generated guide when
    /// it is added to the catalogue, so a typo in a highlight target or an event name
    /// fails loudly instead of silently never completing.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        guide_problem(self, &[])
    }

    /// The first thing wrong with this guide as `platform` shows it (see [`Self::for_platform`]),
    /// or `None` when it is fit to run there.
    ///
    /// The web view may outline a few controls only the browser build has
    /// ([`super::WEB_ONLY_TARGETS`]); the desktop never may.
    #[must_use]
    pub fn problem_on(&self, platform: Platform) -> Option<String> {
        match platform {
            Platform::Desktop => guide_problem(self, &[]),
            Platform::Web => guide_problem(self, super::WEB_ONLY_TARGETS),
        }
    }

    /// This guide as `platform` shows it.
    ///
    /// On the desktop that is the guide itself, unchanged. On the web it is the guide with
    /// the web overlay applied: reworded lines, omitted steps, replaced goals, replaced
    /// highlight targets and fixed lock groups (see [`super::web_view`]). The catalogue is
    /// never filtered or edited; every lesson stays in it once.
    #[must_use]
    pub fn for_platform(&self, platform: Platform) -> Self {
        match platform {
            Platform::Desktop => self.clone(),
            Platform::Web => super::web_view(self),
        }
    }
}

/// The start of the id of a guide generated for a library design.
///
/// A [`super::build_this_design_guide`] id is `build:` followed by the design's key, the UUID
/// the library knows it by (or a catalogue address). Progress is saved under the whole id, so
/// the tutorial browser shows the lesson as done again whenever it is rebuilt.
pub const BUILD_ID_PREFIX: &str = "build:";

/// The longest key a [`BUILD_ID_PREFIX`] id may carry (a UUID is 36 characters).
const MAX_BUILD_KEY_LEN: usize = 300;

/// Whether `id` is a stable guide id: lower-case ASCII words joined by single hyphens, or
/// [`BUILD_ID_PREFIX`] and then a key of visible ASCII characters (no spaces).
#[must_use]
pub fn is_valid_guide_id(id: &str) -> bool {
    if let Some(key) = id.strip_prefix(BUILD_ID_PREFIX) {
        return !key.is_empty()
            && key.len() <= MAX_BUILD_KEY_LEN
            && key.chars().all(|c| c.is_ascii_graphic());
    }
    !id.is_empty()
        && !id.starts_with('-')
        && !id.ends_with('-')
        && !id.contains("--")
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn guide_problem(guide: &Guide, extra_targets: &[&str]) -> Option<String> {
    if !is_valid_guide_id(&guide.id) {
        return Some(format!("{:?} is not a valid guide id", guide.id));
    }
    if let Some(problem) = guide.title_labels.problem(&guide.title, true) {
        return Some(format!("guide {:?}, title: {problem}", guide.id));
    }
    if let Some(problem) = guide.summary_labels.problem(&guide.summary, true) {
        return Some(format!("guide {:?}, summary: {problem}", guide.id));
    }
    if guide.title.trim().is_empty() || guide.summary.trim().is_empty() {
        return Some(format!("guide {:?} needs a title and a summary", guide.id));
    }
    if guide.steps.is_empty() {
        return Some(format!("guide {:?} has no steps", guide.id));
    }
    for (index, step) in guide.steps.iter().enumerate() {
        if let Some(problem) = step_problem(step, extra_targets) {
            return Some(format!(
                "guide {:?}, step {} ({:?}): {problem}",
                guide.id,
                index + 1,
                step.title
            ));
        }
        if guide.steps[..index].iter().any(|s| s.title == step.title) {
            return Some(format!(
                "guide {:?} has two steps titled {:?}",
                guide.id, step.title
            ));
        }
    }
    None
}

fn step_problem(step: &GuideStep, extra_targets: &[&str]) -> Option<String> {
    if let Some(problem) = step.labels_problem() {
        return Some(problem);
    }
    if step.title.trim().is_empty() || step.intro.trim().is_empty() {
        return Some("needs a title and an intro".to_owned());
    }
    if step.actions.iter().any(|action| action.trim().is_empty()) {
        return Some("has a blank action line".to_owned());
    }
    if !super::HIGHLIGHT_TARGETS.contains(&step.highlight_target.as_str())
        && !extra_targets.contains(&step.highlight_target.as_str())
    {
        return Some(format!(
            "unknown highlight target {:?}",
            step.highlight_target
        ));
    }
    if let Some(problem) = step.goal.problem() {
        return Some(problem);
    }
    if let Some(perform) = &step.perform {
        if step.is_manual() {
            return Some("a reading step has nothing to perform".to_owned());
        }
        if let Some(problem) = perform.problem() {
            return Some(format!("its perform is not fit to run: {problem}"));
        }
    }
    if !step.is_manual() {
        if step.actions.is_empty() {
            return Some("an automatic step needs at least one action".to_owned());
        }
        if step.waiting.trim().is_empty() {
            return Some("an automatic step needs its \"waiting for\" text".to_owned());
        }
        if step.check.trim().is_empty() {
            return Some("an automatic step needs a \"look for\" line".to_owned());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{Guide, GuideCategory, GuideStep};

    #[test]
    fn with_steps_appends_the_steps_in_order() {
        let guide = Guide::new(
            "test-guide",
            "Test Guide",
            "An ordered list of steps.",
            GuideCategory::GettingStarted,
        )
        .step(GuideStep::new("First", "An existing step."))
        .with_steps([
            GuideStep::new("Second", "The first step to append."),
            GuideStep::new("Third", "The second step to append."),
        ])
        .with_steps([]);

        let titles: Vec<_> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(titles, ["First", "Second", "Third"]);
    }
}
