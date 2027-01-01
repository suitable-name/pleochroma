//! The pure half of "Edit as Text".
//!
//! What the live check says about the text in the box, the sentences and labels the dialog
//! shows, the rows of the line comparison and the saved-file input a comparison reads. No
//! toolkit, no state, no threads -- a front end hands these functions the design and the
//! texts and puts the answers on screen.

use super::{ApplyPlan, DiffKind, TextBase, TextDiff, TextProblem, capitalise, normalize_text};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design,
    native::{CustomMaterialSnapshot, design_from_str, try_gem_material_from_custom_snapshot},
};
use std::fmt;

#[cfg(test)]
mod tests;

/// Unchanged lines kept on each side of a change in the comparison; longer runs are folded.
pub const DIFF_CONTEXT: usize = 3;

/// The status kind of a sentence that is only information.
pub const KIND_NEUTRAL: i32 = 0;

/// The status kind of a text that is ready to apply.
pub const KIND_READY: i32 = 1;

/// The status kind of a problem with the text (shown in red).
pub const KIND_PROBLEM: i32 = 2;

/// How long after the last keystroke the text is checked.
pub const CHECK_DELAY_MS: u64 = 250;

/// The toast after the edited text was applied to the design.
pub const APPLIED_TEXT: &str = "Applied the text. Undo takes it back in one step.";

/// The toast when Apply found nothing in the text to change in the design.
pub const NOTHING_TO_APPLY_TEXT: &str = "Nothing to apply. The text changes nothing in the design.";

/// The toast when the editor is busy and the Apply click could not be taken.
pub const APPLY_BUSY_TEXT: &str = "The editor is busy. Try Apply again in a moment.";

/// The sentence in the dialog when the editor is busy and the text could not be written.
pub const WRITE_BUSY_TEXT: &str =
    "The editor is busy. Close this window and open it again in a moment.";

/// The sentence when the text in the box was written from another design than the open one.
pub const OTHER_DESIGN_TEXT: &str =
    "The text in the box belongs to another design. Use Revert to write it again.";

/// The label for comparing with the saved file called `name`.
#[must_use]
pub fn saved_file_label(name: &str) -> String {
    format!("the saved file {name}")
}

/// The label for comparing with the original `.asc` file of a bare `.asc` design.
pub const ORIGINAL_ASC_LABEL: &str = "the original .asc file";

/// The label for comparing with the design as it was before the first edit: a library design
/// with its own design file, or a recovered design.
pub const ORIGINAL_DESIGN_LABEL: &str = "the design as it was opened";

/// Why there is no saved file to compare with: the design has not been saved yet.
pub const NOT_SAVED_TEXT: &str =
    "This design has not been saved yet, so there is no saved file to compare with.";

/// Why there is no Baseline to compare with.
pub const NO_BASELINE_TEXT: &str = "There is no Baseline yet.";

/// The label for comparing with the Baseline called `name`.
#[must_use]
pub fn baseline_label(name: &str) -> String {
    format!("the Baseline of \"{name}\"")
}

/// The sentence when the saved file cannot be read, with the reader's `error`.
#[must_use]
pub fn cannot_read_file(error: impl fmt::Display) -> String {
    format!("The file cannot be read. {error}")
}

/// The sentence when the saved file cannot be opened as a design, with the design reader's
/// `error`.
#[must_use]
pub fn cannot_open_as_design(error: impl fmt::Display) -> String {
    format!("The file cannot be opened as a design. {error}")
}

/// The sentence when the session refused to apply the text, with its `reason`.
#[must_use]
pub fn cannot_take_text(reason: &str) -> String {
    format!("The design cannot take this text. {reason}")
}

/// Which other text the comparison shows beside the text in the box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareSource {
    /// The saved file on disk, or the original `.asc` text of a bare `.asc` design.
    SavedFile,
    /// The Baseline kept by Set as Baseline.
    Baseline,
}

impl CompareSource {
    /// The source of a compare request from its chooser index: 0 is the saved file; any other
    /// index is the Baseline.
    #[must_use]
    pub const fn from_index(index: i32) -> Self {
        if index == 0 {
            Self::SavedFile
        } else {
            Self::Baseline
        }
    }
}

/// What a saved file holds, which decides how it is read for the comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedKind {
    /// A design file (`.psdd`).
    Design,
    /// Cutting instructions in `.asc` text.
    Asc,
}

/// The other side of a comparison with the saved file.
#[derive(Debug, Clone, PartialEq)]
pub enum SavedInput {
    /// The design inside a `.psdd` file; the caller solves it and writes its text with the
    /// material the file carries ([`with_embedded_material`]).
    Design {
        /// The design.
        design: Box<Design>,
        /// The custom material the file carries for the design's material, when it has one.
        embedded: Option<Box<GemMaterial>>,
    },
    /// The `.asc` text in the text view's layout, ready to compare line for line.
    Text(String),
}

/// The material a design file's custom-material `snapshot` describes, under `name`.
///
/// The text view takes only its refractive index from it.
///
/// # Errors
///
/// The sentence saying which number of the snapshot cannot be used.
pub fn embedded_material(
    name: &str,
    snapshot: &CustomMaterialSnapshot,
) -> Result<GemMaterial, String> {
    try_gem_material_from_custom_snapshot(name, snapshot).map_err(|error| error.to_string())
}

/// Puts `embedded`, the material a design file carries, in place of any material of its name
/// (ignoring ASCII case) in the catalogue `custom`: the file's own optics write its text.
pub fn with_embedded_material(custom: &mut Vec<GemMaterial>, embedded: GemMaterial) {
    custom.retain(|gem| !gem.name.eq_ignore_ascii_case(&embedded.name));
    custom.push(embedded);
}

/// The design inside a design file's `text` and the custom material the file carries for it.
///
/// # Errors
///
/// The design reader's error in the sentence [`cannot_open_as_design`] gives, or
/// [`embedded_material`]'s.
pub fn saved_design(text: &str) -> Result<(Design, Option<GemMaterial>), String> {
    let loaded = design_from_str(text).map_err(cannot_open_as_design)?;
    let embedded = loaded
        .restorable_custom_material
        .as_ref()
        .zip(loaded.design.material.name.as_deref())
        .map(|(snapshot, name)| embedded_material(name, snapshot))
        .transpose()?;
    Ok((loaded.design, embedded))
}

/// Reads the saved file's `text` for comparing it with the text in the box: a `.psdd`
/// design ([`SavedKind::Design`]) gives its [`Design`], an `.asc` text ([`SavedKind::Asc`])
/// gives its normalized text.
///
/// # Errors
///
/// The sentence shown when the text cannot be opened: for a design file [`saved_design`]'s,
/// for `.asc` text the line-numbered [`TextProblem`] sentence.
pub fn saved_compare_input(kind: SavedKind, text: &str) -> Result<SavedInput, String> {
    match kind {
        SavedKind::Design => saved_design(text).map(|(design, embedded)| SavedInput::Design {
            design: Box::new(design),
            embedded: embedded.map(Box::new),
        }),
        SavedKind::Asc => normalize_text(text)
            .map(SavedInput::Text)
            .map_err(|problem| problem.to_string()),
    }
}

/// What the text in the box amounts to, measured against the text the design wrote.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The text has the same lines as the text the design wrote: nothing to apply.
    Unchanged,
    /// The text cannot be applied, with the line of the problem when there is one.
    Problem(TextProblem),
    /// The text can be applied (or, when [`ApplyPlan::is_noop`], would change nothing).
    Plan(Box<ApplyPlan>),
}

/// Whether two texts have the same lines (trailing line breaks and the kind of line break
/// do not count).
#[must_use]
pub fn same_lines(a: &str, b: &str) -> bool {
    a.trim_end_matches(['\r', '\n'])
        .lines()
        .eq(b.trim_end_matches(['\r', '\n']).lines())
}

/// The first parser note that says part of the edited text was ignored, as a red problem on
/// its line; `None` when nothing was ignored.
#[must_use]
pub fn ignored_line_problem(ignored: &[String]) -> Option<TextProblem> {
    let warning = ignored.first()?;
    let (line, message) = match warning.split_once(": ") {
        Some((head, rest)) => (
            head.strip_prefix("line ")
                .and_then(|number| number.parse::<usize>().ok()),
            rest,
        ),
        None => (None, warning.as_str()),
    };
    Some(TextProblem::at(line, capitalise(message)))
}

/// Checks `edited` against the design: `base` is the text the design wrote (see
/// [`super::generate_text`]) and `custom` the custom materials it was written with.
#[must_use]
pub fn evaluate(design: &Design, base: &str, edited: &str, custom: &[GemMaterial]) -> Outcome {
    match TextBase::from_text(design, base, custom) {
        Err(problem) => Outcome::Problem(problem),
        Ok(_) if same_lines(base, edited) => Outcome::Unchanged,
        Ok(current) => plan_outcome(current.plan_apply(design, edited, custom)),
    }
}

/// Checks a dialog edit without solving again. Even an untouched buffer must belong to
/// the current design before it can be reported as unchanged.
#[must_use]
pub fn evaluate_base(
    design: &Design,
    base: &TextBase,
    edited: &str,
    custom: &[GemMaterial],
) -> Outcome {
    if same_lines(base.text(), edited) {
        return base
            .check_source(design)
            .map_or_else(Outcome::Problem, |()| Outcome::Unchanged);
    }
    plan_outcome(base.plan_apply(design, edited, custom))
}

fn plan_outcome(result: Result<ApplyPlan, TextProblem>) -> Outcome {
    match result {
        Ok(plan) => ignored_line_problem(plan.ignored_warnings())
            .map_or_else(|| Outcome::Plan(Box::new(plan)), Outcome::Problem),
        Err(problem) => Outcome::Problem(problem),
    }
}

/// What the dialog shows for an [`Outcome`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelView {
    /// The one-sentence live check.
    pub status: String,
    /// How to color it: [`KIND_NEUTRAL`], [`KIND_READY`] or [`KIND_PROBLEM`].
    pub kind: i32,
    /// What applying the text would change.
    pub changed: Vec<String>,
    /// What applying the text would lose or ignore.
    pub lost: Vec<String>,
    /// Whether the Apply button is available.
    pub can_apply: bool,
}

impl PanelView {
    /// A view with a sentence and nothing else.
    #[must_use]
    pub fn sentence(status: impl Into<String>, kind: i32) -> Self {
        Self {
            status: status.into(),
            kind,
            changed: Vec::new(),
            lost: Vec::new(),
            can_apply: false,
        }
    }

    /// The view of a dialog that has no text to check yet.
    #[must_use]
    pub fn empty() -> Self {
        Self::sentence("", KIND_NEUTRAL)
    }

    /// The view of a problem with `message`.
    #[must_use]
    pub fn problem(message: impl Into<String>) -> Self {
        Self::sentence(message, KIND_PROBLEM)
    }
}

/// The sentence for a text that has not been edited yet.
pub const UNCHANGED_SENTENCE: &str = "No changes yet. Edit the text, then choose Apply.";

/// The sentence for a text that differs from the design's but means the same design.
pub const NOTHING_SENTENCE: &str =
    "These edits change nothing in the design (spacing and blank lines are not kept).";

/// The sentence for a text that can be applied.
pub const READY_SENTENCE: &str =
    "The text is valid. Apply changes the design in one step that Undo takes back.";

/// The dialog's live check for `outcome`.
#[must_use]
pub fn panel_view(outcome: &Outcome) -> PanelView {
    match outcome {
        Outcome::Unchanged => PanelView::sentence(UNCHANGED_SENTENCE, KIND_NEUTRAL),
        Outcome::Problem(problem) => PanelView::sentence(problem.to_string(), KIND_PROBLEM),
        Outcome::Plan(plan) if plan.is_noop() => PanelView {
            lost: plan.report.lost.clone(),
            ..PanelView::sentence(NOTHING_SENTENCE, KIND_NEUTRAL)
        },
        Outcome::Plan(plan) => PanelView {
            changed: plan.report.changed.clone(),
            lost: plan.report.lost.clone(),
            can_apply: true,
            ..PanelView::sentence(READY_SENTENCE, KIND_READY)
        },
    }
}

/// The problem shown when the design moved on while the dialog was open.
#[must_use]
pub fn design_moved_problem() -> TextProblem {
    TextProblem {
        line: None,
        message: "The design changed while this window was open. Use Revert to write the text \
                  again."
            .to_owned(),
    }
}

/// One row of the comparison as the dialog shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowView {
    /// The kind of row: 0 in both texts, 1 added, 2 removed, 3 folded unchanged lines.
    pub kind: i32,
    /// The line number in the other text; empty for an added line.
    pub old_line: String,
    /// The line number in the text in the box; empty for a removed line.
    pub new_line: String,
    /// The line, or for a folded run how many lines it holds.
    pub text: String,
}

/// The comparison as the dialog shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompareView {
    /// What is being compared with what.
    pub title: String,
    /// The counts, and what added and removed mean.
    pub summary: String,
    /// The rows, runs of unchanged lines folded.
    pub rows: Vec<RowView>,
}

/// The integer kind code of a diff row.
#[must_use]
pub const fn kind_code(kind: DiffKind) -> i32 {
    match kind {
        DiffKind::Same => 0,
        DiffKind::Added => 1,
        DiffKind::Removed => 2,
        DiffKind::Skipped => 3,
    }
}

/// A line number as the dialog shows it; empty where the line is not in that text.
#[must_use]
pub fn number(line: Option<usize>) -> String {
    line.map_or_else(String::new, |line| line.to_string())
}

/// The heading of a comparison with the other text called `label`.
#[must_use]
pub fn compare_title(label: &str) -> String {
    format!("Comparing {label} with the text in the box")
}

/// The comparison of the other text (`label` names it, for example "the snapshot") with the
/// text in the box, as `diff` (the other text is the old side, the box the new side).
#[must_use]
pub fn compare_view(label: &str, diff: &TextDiff) -> CompareView {
    let rows = if diff.is_identical() {
        diff.rows.clone()
    } else {
        diff.collapsed(DIFF_CONTEXT)
    };
    let summary = if diff.is_identical() {
        diff.summary()
    } else {
        format!(
            "{} Added lines are only in the text box, removed lines only in {label}.",
            diff.summary()
        )
    };
    CompareView {
        title: compare_title(label),
        summary,
        rows: rows
            .into_iter()
            .map(|row| RowView {
                kind: kind_code(row.kind),
                old_line: number(row.old_line),
                new_line: number(row.new_line),
                text: row.text,
            })
            .collect(),
    }
}

/// The view shown instead of a comparison that could not be made.
#[must_use]
pub fn compare_failure_view(label: &str, reason: &str) -> CompareView {
    CompareView {
        title: format!("Cannot compare with {label}"),
        summary: reason.to_owned(),
        rows: Vec::new(),
    }
}
