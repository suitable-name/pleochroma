//! The web overlay: the browser build's wording of a lesson, as data on top of the catalogue.
//!
//! A [`GuideOverlay`] belongs to one lesson id. It can reword text (a whole line, or a fragment of
//! any line), drop a line, omit a step, give a step another title, replace a step's goal, point a
//! step at another highlight target and fix which control groups a step leaves usable. Nothing in
//! it touches the catalogue: [`web_view`] copies the desktop guide and applies the overlay to the
//! copy, so the desktop sees its lessons exactly as written.
//!
//! One rule applies to every web guide, overlay or not: the Stone tab place rule of
//! [`STONE_TAB_PLACES`] moves the desktop's way to the tab to the inspector's.

mod edits;
mod generated;
#[cfg(test)]
mod generated_tests;
#[cfg(test)]
mod markup_tests;

use crate::guide::{
    Goal, Group, Guide, GuideStep, GuideText, Perform, StepField, default_perform,
    label::marks_problem,
};
use edits::{Written, edit_step, prepare, report_missing, valid_heading};
use std::sync::OnceLock;

/// Highlight targets only the browser build has; a desktop guide may not name them.
///
/// `schedule_cutting_sheet` and `schedule_diagram` are the Cutting Sheet (HTML) and Diagram (PNG)
/// buttons of the Cutting Instructions tab: the nearest controls that can be outlined, since the File menu
/// items they stand in for are native menu entries that cannot be. `live_render_tab` is the
/// browser's Render tab and `lighting_combo` its Lighting list; the desktop has neither.
pub const WEB_ONLY_TARGETS: &[&str] = &[
    "schedule_cutting_sheet",
    "schedule_diagram",
    "live_render_tab",
    "lighting_combo",
];

/// Highlight targets of offered lessons that name a native menu item of the web build.
///
/// A menu item cannot be outlined, so these steps show their outline target only as text until the
/// web build chooses a proxy for each. A guard test of the web build may use this list to allow a
/// target that draws nothing.
pub const WEB_TEXT_ONLY_TARGETS: &[&str] = &[
    "retarget_button",
    "snapshot_button",
    "compare_button",
    "save_button",
    "open_button",
    "export_asc_button",
    "export_menu",
];

/// One change to the text of a step.
///
/// A text is the intro, the "look for" line, the explanation, the "waiting for" text or one
/// action line. A step's title is changed with [`StepOverlay::retitle`] only.
/// Find and replacement strings are authored text. Use [`Self::Material`] for
/// material names, since their brackets are data on both sides of the edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextEdit {
    /// Replaces every text that is exactly `from` with `to`.
    Line {
        /// The desktop line, word for word.
        from: String,
        /// The web line.
        to: String,
    },
    /// Replaces every occurrence of the fragment `find` in every text with `with`.
    Sub {
        /// The fragment to find.
        find: String,
        /// What replaces it.
        with: String,
    },
    /// Removes the action line that is exactly `line`, or empties the "look for" or explanation
    /// text that is exactly `line`.
    Drop {
        /// The desktop line, word for word.
        line: String,
    },
    /// Reword the material instruction while retaining its literal name.
    Material {
        /// The exact material name, including any brackets.
        material: String,
    },
}

impl TextEdit {
    /// Replaces the whole line `from` with `to`.
    #[must_use]
    pub fn line(from: impl Into<String>, to: impl Into<String>) -> Self {
        Self::Line {
            from: from.into(),
            to: to.into(),
        }
    }

    /// Replaces the fragment `find` with `with` wherever it occurs.
    #[must_use]
    pub fn sub(find: impl Into<String>, with: impl Into<String>) -> Self {
        Self::Sub {
            find: find.into(),
            with: with.into(),
        }
    }

    /// Drops the line `line`.
    #[must_use]
    pub fn drop_line(line: impl Into<String>) -> Self {
        Self::Drop { line: line.into() }
    }

    /// A short description for a message about an edit that matched nothing.
    fn describe(&self) -> String {
        match self {
            Self::Line { from, .. } => format!("line {from:?}"),
            Self::Sub { find, .. } => format!("fragment {find:?}"),
            Self::Drop { line } => format!("dropped line {line:?}"),
            Self::Material { material } => {
                let fragment = format!("Set Material to {material}. It applies at once.");
                format!("fragment {fragment:?}")
            }
        }
    }
}

/// A replacement goal for a step whose desktop goal cannot happen on the web.
#[derive(Clone, Debug)]
pub struct GoalFix {
    /// What completes the step on the web.
    pub goal: Goal,
    /// The "Waiting for: ..." text for it.
    pub waiting: String,
    /// What Next does for it, or `None` for the recipe the goal implies ([`default_perform`]).
    pub perform: Option<Perform>,
}

/// How one step of a lesson differs on the web.
#[derive(Clone, Debug, Default)]
pub struct StepOverlay {
    /// The step's title in the catalogue; it names the step.
    pub step: String,
    /// The step does not exist on the web.
    pub omit: bool,
    /// The step's title on the web.
    pub retitle: Option<String>,
    /// Text changes inside this step.
    pub edits: Vec<TextEdit>,
    /// A goal to replace the step's own.
    pub goal: Option<GoalFix>,
    /// The highlight target on the web, instead of the catalogue's.
    pub highlight: Option<String>,
    /// Control groups the web step leaves usable in addition to the catalogue's.
    pub allow_add: Vec<Group>,
    /// Control groups the web step locks although the catalogue leaves them usable.
    pub allow_remove: Vec<Group>,
}

impl StepOverlay {
    /// An overlay for the step called `step` in the catalogue; add changes with the builder calls.
    #[must_use]
    pub fn of(step: impl Into<String>) -> Self {
        Self {
            step: step.into(),
            ..Self::default()
        }
    }

    /// An overlay that removes the step called `step` from the web lesson.
    #[must_use]
    pub fn omitted(step: impl Into<String>) -> Self {
        Self {
            omit: true,
            ..Self::of(step)
        }
    }

    /// Gives the step another title on the web.
    #[must_use]
    pub fn retitle(mut self, title: impl Into<String>) -> Self {
        self.retitle = Some(title.into());
        self
    }

    /// Adds [`TextEdit::line`].
    #[must_use]
    pub fn line(mut self, from: impl Into<String>, to: impl Into<String>) -> Self {
        self.edits.push(TextEdit::line(from, to));
        self
    }

    /// Adds [`TextEdit::sub`].
    #[must_use]
    pub fn sub(mut self, find: impl Into<String>, with: impl Into<String>) -> Self {
        self.edits.push(TextEdit::sub(find, with));
        self
    }

    /// Adds [`TextEdit::drop_line`].
    #[must_use]
    pub fn drop_line(mut self, line: impl Into<String>) -> Self {
        self.edits.push(TextEdit::drop_line(line));
        self
    }

    /// Replaces the step's goal and its "waiting for" text; Next then does what the goal implies.
    #[must_use]
    pub fn goal(mut self, goal: Goal, waiting: impl Into<String>) -> Self {
        self.goal = Some(GoalFix {
            goal,
            waiting: waiting.into(),
            perform: None,
        });
        self
    }

    /// Replaces the step's goal and its "waiting for" text, with Next's recipe fixed to
    /// `perform`.
    #[must_use]
    pub fn goal_with_perform(
        mut self,
        goal: Goal,
        waiting: impl Into<String>,
        perform: Perform,
    ) -> Self {
        self.goal = Some(GoalFix {
            goal,
            waiting: waiting.into(),
            perform: Some(perform),
        });
        self
    }

    /// Outlines `target` on the web instead of the catalogue's target.
    #[must_use]
    pub fn highlight(mut self, target: impl Into<String>) -> Self {
        self.highlight = Some(target.into());
        self
    }

    /// Leaves `groups` usable on the web in addition to the catalogue's.
    #[must_use]
    pub fn allow_add(mut self, groups: &[Group]) -> Self {
        self.allow_add.extend_from_slice(groups);
        self
    }

    /// Locks `groups` on the web although the catalogue leaves them usable.
    #[must_use]
    pub fn allow_remove(mut self, groups: &[Group]) -> Self {
        self.allow_remove.extend_from_slice(groups);
        self
    }
}

/// How one lesson differs on the web.
#[derive(Clone, Debug, Default)]
pub struct GuideOverlay {
    /// The lesson id.
    pub guide: String,
    /// The lesson's title on the web.
    pub title: Option<String>,
    /// The lesson's one-line summary on the web.
    pub summary: Option<String>,
    /// Text changes applied to every step that is kept.
    pub edits: Vec<TextEdit>,
    /// Per-step changes.
    pub steps: Vec<StepOverlay>,
}

impl GuideOverlay {
    /// An overlay for lesson `guide`; add changes with the builder calls.
    #[must_use]
    pub fn new(guide: impl Into<String>) -> Self {
        Self {
            guide: guide.into(),
            ..Self::default()
        }
    }

    /// Gives the lesson another title on the web.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Gives the lesson another summary on the web.
    #[must_use]
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Adds a text change that applies to every step.
    #[must_use]
    pub fn edit(mut self, edit: TextEdit) -> Self {
        self.edits.push(edit);
        self
    }

    /// Adds text changes that apply to every step.
    #[must_use]
    pub fn edits(mut self, edits: impl IntoIterator<Item = TextEdit>) -> Self {
        self.edits.extend(edits);
        self
    }

    /// Adds a step overlay.
    #[must_use]
    pub fn step(mut self, step: StepOverlay) -> Self {
        self.steps.push(step);
        self
    }

    /// Removes the step called `title` from the web lesson.
    #[must_use]
    pub fn omit(self, title: impl Into<String>) -> Self {
        self.step(StepOverlay::omitted(title))
    }
}

/// The desktop's toasts are the browser's messages. A fragment edit: it fixes only text
/// already in the lesson, never the output of another edit.
#[must_use]
pub(super) fn toast_is_message() -> TextEdit {
    TextEdit::sub("toast", "message")
}

/// The Render tab's goal, whatever QUALITY says: Path-Traced (view mode 1) or Ray-Traced
/// (view mode 4).
#[must_use]
pub(super) fn render_tab_goal() -> Goal {
    Goal::Any(vec![Goal::ViewMode(1), Goal::ViewMode(4)])
}

/// Every overlay, built once.
fn overlays() -> &'static [GuideOverlay] {
    static OVERLAYS: OnceLock<Vec<GuideOverlay>> = OnceLock::new();
    OVERLAYS.get_or_init(|| {
        let mut all = Vec::new();
        all.extend(super::data_tiers::overlays());
        all.extend(super::data_solving::overlays());
        all.extend(super::data_viewing::overlays());
        all.extend(super::data_variants::overlays());
        all.extend(super::data_structure::overlays());
        all.extend(super::data_app::overlays());
        all.extend(super::data_features::overlays());
        all.extend(super::data_improving::overlays());
        all.extend(super::data_materials::overlays());
        all.extend(super::data_planner::overlays());
        all.extend(super::data_render_jobs::overlays());
        all
    })
}

/// The overlays that name the browser's controls where the desktop's differ (`data_desktop_ui`),
/// built once. Applied after the lesson's own overlay.
fn control_overlays() -> &'static [GuideOverlay] {
    static OVERLAYS: OnceLock<Vec<GuideOverlay>> = OnceLock::new();
    OVERLAYS.get_or_init(super::data_desktop_ui::overlays)
}

/// The overlay of lesson `id`, if it has one.
pub(super) fn overlay_for(id: &str) -> Option<&'static GuideOverlay> {
    overlays().iter().find(|overlay| overlay.guide == id)
}

/// Every overlay, for the tests that check them against the catalogue.
#[cfg(test)]
pub(super) fn all_overlays() -> &'static [GuideOverlay] {
    overlays()
}

/// The control overlay of lesson `id`, if it has one.
pub(super) fn control_overlay_for(id: &str) -> Option<&'static GuideOverlay> {
    control_overlays()
        .iter()
        .find(|overlay| overlay.guide == id)
}

/// Every control overlay, for the tests that check them against the catalogue.
#[cfg(test)]
pub(super) fn all_control_overlays() -> &'static [GuideOverlay] {
    control_overlays()
}

/// `guide` as the browser build shows it.
///
/// A lesson without a lesson overlay still gets its control wording and the platform rules
/// (the Stone tab place rule).
#[must_use]
pub fn web_view(guide: &Guide) -> Guide {
    web_adapt(guide).0
}

/// `guide` as the browser build shows it, with diagnostics for invalid edits,
/// ambiguous matches and stale overlay wording in either pass.
///
/// The list is empty for a healthy overlay and for a lesson with no overlay of either pass.
#[must_use]
pub fn web_adapt(guide: &Guide) -> (Guide, Vec<String>) {
    adapt_with_overlays(
        guide,
        overlay_for(&guide.id)
            .into_iter()
            .chain(control_overlay_for(&guide.id)),
    )
}

/// `guide` as the browser build shows it once `overlays` are applied on top of the generated
/// lesson wording and the platform rules, with diagnostics for invalid edits, ambiguous matches
/// and stale overlay wording.
pub(super) fn adapt_with_overlays<'a>(
    guide: &Guide,
    overlays: impl IntoIterator<Item = &'a GuideOverlay>,
) -> (Guide, Vec<String>) {
    let (view, problems, _) = adapt_traced(guide, overlays);
    (view, problems)
}

/// [`adapt_with_overlays`], with the order dependences between the edits as a third list: each
/// match that reached into text an earlier edit of the same step and field wrote, in any pass.
pub(super) fn adapt_traced<'a>(
    guide: &Guide,
    overlays: impl IntoIterator<Item = &'a GuideOverlay>,
) -> (Guide, Vec<String>, Vec<String>) {
    let mut view = guide.clone();
    let mut problems = Vec::new();
    let mut written = vec![Written::default(); view.steps.len()];
    generated::adapt(&mut view, &mut written, &mut problems);
    for overlay in overlays {
        apply_overlay(&mut view, overlay, &mut written, &mut problems);
    }
    let id = view.id.clone();
    for step in &mut view.steps {
        apply_platform_rules(step, &id, &mut problems);
    }
    let dependencies = written
        .into_iter()
        .flat_map(|step| step.dependencies)
        .collect();
    (view, problems, dependencies)
}

/// Applies `overlay` to `guide`; `written` holds one entry for each step, and loses the
/// omitted ones with them.
fn apply_overlay(
    guide: &mut Guide,
    overlay: &GuideOverlay,
    written: &mut Vec<Written>,
    problems: &mut Vec<String>,
) {
    let id = &overlay.guide;
    if let Some(title) = &overlay.title
        && valid_heading(title, &format!("{id} title"), problems)
    {
        guide.set_title(title);
    }
    if let Some(summary) = &overlay.summary
        && valid_heading(summary, &format!("{id} summary"), problems)
    {
        guide.set_summary(summary);
    }
    let titles: Vec<String> = guide.steps.iter().map(|step| step.title.clone()).collect();
    let mut omitted = vec![false; titles.len()];
    for change in &overlay.steps {
        let location = format!("{id} / {:?}", change.step);
        // Diagnose invalid authored text even if the step has gone away.
        let mut edits = prepare(&change.edits, &location, problems);
        let title = change
            .retitle
            .as_ref()
            .filter(|title| valid_heading(title, &format!("{location} title"), problems));
        let goal = change.goal.as_ref().filter(|fix| {
            marks_problem(&fix.waiting).is_none_or(|problem| {
                problems.push(format!("{location} waiting: {problem}"));
                false
            })
        });
        let Some(at) = titles.iter().position(|title| *title == change.step) else {
            problems.push(format!("{id}: no step is titled {:?}", change.step));
            continue;
        };
        if change.omit {
            omitted[at] = true;
            continue;
        }
        let step = &mut guide.steps[at];
        edit_step(step, &mut edits, id, &mut written[at], problems);
        report_missing(&edits, &location, problems);
        if let Some(title) = title {
            step.set_text(StepField::Title, title);
        }
        if let Some(fix) = goal {
            step.goal = fix.goal.clone();
            let replaced = 0..step.waiting.len();
            if step.set_text(StepField::Waiting, &fix.waiting) {
                written[at].wrote(StepField::Waiting, &replaced, step.waiting.len());
            }
            step.perform = fix.perform.clone().or_else(|| default_perform(&fix.goal));
        }
        apply_controls(step, change);
    }
    let mut edits = prepare(&overlay.edits, id, problems);
    for ((step, written), gone) in guide.steps.iter_mut().zip(written.iter_mut()).zip(&omitted) {
        if !gone {
            edit_step(step, &mut edits, id, written, problems);
        }
    }
    report_missing(&edits, id, problems);
    let mut keep = omitted.iter().map(|gone| !gone);
    guide.steps.retain(|_| keep.next().unwrap_or(true));
    let mut keep = omitted.iter().map(|gone| !gone);
    written.retain(|_| keep.next().unwrap_or(true));
}

fn apply_controls(step: &mut GuideStep, overlay: &StepOverlay) {
    if let Some(target) = &overlay.highlight {
        step.highlight_target.clone_from(target);
    }
    for group in &overlay.allow_add {
        if !step.allow.contains(group) {
            step.allow.push(*group);
        }
    }
    step.allow
        .retain(|group| !overlay.allow_remove.contains(group));
}

/// The desktop's way to the Stone tab and the browser's: the tab is the inspector's Stone pill.
///
/// Each pair is a fragment of the desktop's text and the browser's wording. The pairs are
/// applied in order, so the longer form of a place comes before its shorter ending. The browser
/// wording marks the Stone tab as a control name so the lesson keeps its control labels.
pub(super) const STONE_TAB_PLACES: &[(&str, &str)] = &[
    (
        "the Stone tab of the side panel (View > Stone Properties..., or Ctrl+Alt+1)",
        "the [[Stone]] tab of the inspector, below the tier table",
    ),
    (
        "the Stone tab in the tab row of the side panel (or press Ctrl+Alt+1)",
        "the [[Stone]] tab in the inspector's tab row, below the tier table",
    ),
    (
        "the Stone tab (the Stone button of the tab row, or Ctrl+Alt+1)",
        "the [[Stone]] tab (the Stone pill of the inspector, below the tier table)",
    ),
    (
        "the Stone tab of the side panel (Ctrl+Alt+1)",
        "the [[Stone]] tab of the inspector",
    ),
    (
        "the Stone tab of the side panel",
        "the [[Stone]] tab of the inspector",
    ),
];

/// The desktop's way to the Stone tab rewritten into the browser's.
fn stone_tab_places(text: &str) -> String {
    STONE_TAB_PLACES
        .iter()
        .fold(text.to_owned(), |text, &(from, to)| text.replace(from, to))
}

/// The rules every web step follows: the way to the Stone tab is the inspector's.
///
/// Literal data and control names keep their spans: a pair never rewrites literal data, and a
/// match that would split a control name is left alone.
fn apply_platform_rules(step: &mut GuideStep, id: &str, problems: &mut Vec<String>) {
    for field in std::iter::once(StepField::Title).chain(step.fields()) {
        for &(from, _) in STONE_TAB_PLACES {
            let mut at = 0;
            loop {
                let text = step.text(field);
                let Some(offset) = text[at..].find(from) else {
                    break;
                };
                let start = at + offset;
                let end = start + from.len();
                let range = start..end;
                let in_literal = step
                    .literal_ranges(field)
                    .any(|bytes| bytes.start < range.end && range.start < bytes.end);
                let splits_control = step.control_ranges(field).any(|bytes| {
                    [range.start, range.end]
                        .into_iter()
                        .any(|edge| bytes.start < edge && edge < bytes.end)
                });
                if in_literal || splits_control {
                    at = end;
                    continue;
                }
                let replacement = GuideText::from(stone_tab_places(&text[range.clone()]));
                let next = start + replacement.as_str().len();
                if let Err(problem) = step.replace_range(field, range, replacement) {
                    problems.push(format!(
                        "{id} / {:?} {field:?}: {from:?}: {problem}",
                        step.title
                    ));
                    at = end;
                } else {
                    at = next;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guide::GuideCategory;

    fn sample() -> Guide {
        Guide::new("sample", "Sample", "A sample.", GuideCategory::Tiers)
            .step(
                GuideStep::new("First", "Click the Solid tab.")
                    .actions(["Click A.", "Click B.", "Click C."])
                    .check("A shows.")
                    .why("Because A."),
            )
            .step(GuideStep::new("Second", "Second intro.").actions(["Click D."]))
    }

    fn adapt_with(overlay: &GuideOverlay) -> (Guide, Vec<String>) {
        let mut guide = sample();
        let mut unmatched = Vec::new();
        let mut written = vec![Written::default(); guide.steps.len()];
        apply_overlay(&mut guide, overlay, &mut written, &mut unmatched);
        (guide, unmatched)
    }

    #[test]
    fn a_line_edit_replaces_whole_lines_only() {
        let overlay = GuideOverlay::new("sample")
            .step(StepOverlay::of("First").line("Click A.", "Press A."))
            .step(StepOverlay::of("Second").line("Click", "Press"));
        let (guide, unmatched) = adapt_with(&overlay);
        assert_eq!(guide.steps[0].actions, ["Press A.", "Click B.", "Click C."]);
        assert_eq!(guide.steps[1].actions, ["Click D."]);
        assert_eq!(unmatched.len(), 1, "{unmatched:?}");
    }

    #[test]
    fn a_fragment_edit_reaches_every_text_of_the_step() {
        let overlay = GuideOverlay::new("sample").step(StepOverlay::of("First").sub("A", "Z"));
        let (guide, unmatched) = adapt_with(&overlay);
        let step = &guide.steps[0];
        assert_eq!(step.actions, ["Click Z.", "Click B.", "Click C."]);
        assert_eq!(step.check, "Z shows.");
        assert_eq!(step.why, "Because Z.");
        assert_eq!(step.intro, "Click the Solid tab.");
        assert_eq!(unmatched, [] as [String; 0]);
        assert_eq!(guide.steps[1].actions, ["Click D."]);
    }

    #[test]
    fn a_guide_wide_edit_reaches_every_kept_step() {
        let overlay = GuideOverlay::new("sample")
            .edit(TextEdit::sub("Click", "Press"))
            .omit("Second");
        let (guide, unmatched) = adapt_with(&overlay);
        assert_eq!(unmatched, [] as [String; 0]);
        assert_eq!(guide.steps.len(), 1);
        assert_eq!(guide.steps[0].intro, "Press the Solid tab.");
        assert_eq!(guide.steps[0].actions, ["Press A.", "Press B.", "Press C."]);
    }

    #[test]
    fn a_drop_removes_an_action_and_empties_an_explanation() {
        let overlay = GuideOverlay::new("sample").step(
            StepOverlay::of("First")
                .drop_line("Click B.")
                .drop_line("Because A."),
        );
        let (guide, unmatched) = adapt_with(&overlay);
        assert_eq!(unmatched, [] as [String; 0]);
        assert_eq!(guide.steps[0].actions, ["Click A.", "Click C."]);
        assert_eq!(guide.steps[0].why, "");
    }

    #[test]
    fn a_step_can_be_retitled_and_a_missing_step_is_reported() {
        let overlay = GuideOverlay::new("sample")
            .title("Web sample")
            .summary("A web sample.")
            .step(StepOverlay::of("First").retitle("Opening"))
            .step(StepOverlay::of("Third").line("x", "y"));
        let (guide, unmatched) = adapt_with(&overlay);
        assert_eq!(guide.title, "Web sample");
        assert_eq!(guide.summary, "A web sample.");
        assert_eq!(guide.steps[0].title, "Opening");
        assert_eq!(unmatched.len(), 1, "{unmatched:?}");
    }

    #[test]
    fn a_replaced_goal_brings_its_waiting_text_and_its_recipe() {
        let overlay = GuideOverlay::new("sample")
            .step(StepOverlay::of("Second").goal(Goal::ViewMode(3), "The Diagram view"));
        let (guide, unmatched) = adapt_with(&overlay);
        assert_eq!(unmatched, [] as [String; 0]);
        let step = &guide.steps[1];
        assert!(matches!(step.goal, Goal::ViewMode(3)));
        assert_eq!(step.waiting, "The Diagram view");
        assert!(matches!(step.perform, Some(Perform::ViewMode(3))));
    }

    #[test]
    fn a_step_can_name_another_highlight_target_and_more_groups() {
        let overlay = GuideOverlay::new("sample").step(
            StepOverlay::of("First")
                .highlight("preform_tab")
                .allow_add(&[Group::PreformTab])
                .allow_remove(&[Group::History]),
        );
        let (guide, _) = adapt_with(&overlay);
        let step = &guide.steps[0];
        assert_eq!(step.highlight_target, "preform_tab");
        assert!(step.allow.contains(&Group::PreformTab));
        assert!(!step.allow.contains(&Group::History));
    }
}
