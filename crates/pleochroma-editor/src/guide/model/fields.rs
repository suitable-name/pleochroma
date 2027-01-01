//! Read and edit a step through the same field keys the lesson checks use.

use std::ops::Range;

use super::{Guide, GuideStep, GuideText, Labels, PLAIN};

/// A step's heading or one line of its body. Action indices start at zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StepField {
    /// Step heading. Control marks are forbidden here.
    Title,
    /// Context sentence.
    Intro,
    /// One numbered action.
    Action(usize),
    /// The "Look for" line.
    Check,
    /// Additional explanation.
    Why,
    /// The "Waiting for" line.
    Waiting,
}

#[derive(Clone, Debug, Default)]
pub(super) struct StepLabels {
    pub(super) title: Labels,
    pub(super) intro: Labels,
    pub(super) actions: Vec<Labels>,
    pub(super) check: Labels,
    pub(super) why: Labels,
    pub(super) waiting: Labels,
}

impl GuideStep {
    /// A copy ready for display. Builders already project every field, so this
    /// keeps control names and literal spans intact without reparsing any string.
    #[must_use]
    pub fn for_screen(&self) -> Self {
        self.clone()
    }

    /// The body fields in reading order, including each action separately.
    pub fn fields(&self) -> impl Iterator<Item = StepField> + use<> {
        std::iter::once(StepField::Intro)
            .chain((0..self.actions.len()).map(StepField::Action))
            .chain([StepField::Check, StepField::Why, StepField::Waiting])
    }

    /// Visible text of a field. An absent action reads as an empty line.
    #[must_use]
    pub fn text(&self, field: StepField) -> &str {
        match field {
            StepField::Title => &self.title,
            StepField::Intro => &self.intro,
            StepField::Action(at) => self.actions.get(at).map_or("", String::as_str),
            StepField::Check => &self.check,
            StepField::Why => &self.why,
            StepField::Waiting => &self.waiting,
        }
    }

    fn actions_out_of_sync(&self) -> bool {
        self.actions.len() != self.labels.actions.len()
            && self.labels.actions.iter().any(|labels| !labels.is_plain())
    }

    fn labels(&self, field: StepField) -> &Labels {
        match field {
            StepField::Title => &self.labels.title,
            StepField::Intro => &self.labels.intro,
            StepField::Action(_) if self.actions_out_of_sync() => &PLAIN,
            StepField::Action(at) => self.labels.actions.get(at).unwrap_or(&PLAIN),
            StepField::Check => &self.labels.check,
            StepField::Why => &self.labels.why,
            StepField::Waiting => &self.labels.waiting,
        }
    }

    /// Byte ranges of marked controls in the displayed field, in order.
    pub fn control_ranges(&self, field: StepField) -> impl Iterator<Item = Range<usize>> {
        self.labels(field).controls(self.text(field))
    }

    /// Byte ranges of inserted literal data in the displayed field, in order.
    pub fn literal_ranges(&self, field: StepField) -> impl Iterator<Item = Range<usize>> {
        self.labels(field).literals(self.text(field))
    }

    /// Whether a nonempty visible byte range overlaps inserted data.
    #[must_use]
    pub fn has_literal(&self, field: StepField, range: Range<usize>) -> bool {
        !range.is_empty()
            && self
                .literal_ranges(field)
                .any(|data| data.start < range.end && range.start < data.end)
    }

    /// The marked names in this field, retaining repetitions.
    #[must_use]
    pub fn field_control_names(&self, field: StepField) -> Vec<&str> {
        let visible = self.text(field);
        self.control_ranges(field)
            .map(|range| &visible[range])
            .collect()
    }

    /// All body control names, in reading order.
    #[must_use]
    pub fn control_names(&self) -> Vec<&str> {
        self.fields()
            .flat_map(|field| self.field_control_names(field))
            .collect()
    }

    /// Authored prose only, omitting both control names and inserted data.
    #[must_use]
    pub fn outside_marks(&self, field: StepField) -> String {
        self.labels(field).prose(self.text(field))
    }

    /// Replace a whole line and its annotations. Returns false for an absent
    /// action or a directly resized action list with ambiguous labels.
    pub fn set_text(&mut self, field: StepField, text: impl Into<GuideText>) -> bool {
        let (visible, labels) = match field {
            StepField::Title => (&mut self.title, &mut self.labels.title),
            StepField::Intro => (&mut self.intro, &mut self.labels.intro),
            StepField::Action(at) => {
                if at >= self.actions.len() || self.actions_out_of_sync() {
                    return false;
                }
                self.labels
                    .actions
                    .resize_with(self.actions.len(), Labels::default);
                (&mut self.actions[at], &mut self.labels.actions[at])
            }
            StepField::Check => (&mut self.check, &mut self.labels.check),
            StepField::Why => (&mut self.why, &mut self.labels.why),
            StepField::Waiting => (&mut self.waiting, &mut self.labels.waiting),
        };
        (*visible, *labels) = Labels::split(text);
        true
    }

    /// Replace a visible UTF-8 byte range, keeping all unaffected annotations.
    ///
    /// # Errors
    ///
    /// Rejects invalid ranges, stale metadata and edits splitting a control or
    /// literal. A replacement spanning data must repeat the same literal parts.
    pub fn replace_range(
        &mut self,
        field: StepField,
        range: Range<usize>,
        replacement: impl Into<GuideText>,
    ) -> Result<(), String> {
        let visible = self.text(field);
        let original = self
            .labels(field)
            .checked_text(visible, field == StepField::Title)?;
        let text = original.replace(range, replacement.into())?;
        if self.set_text(field, text) {
            Ok(())
        } else {
            Err(format!("cannot replace {field:?}"))
        }
    }

    /// Remove an action along with its labels. Returns false for a missing
    /// action or a list with stale or invalid annotations.
    pub fn remove_action(&mut self, index: usize) -> bool {
        if index >= self.actions.len()
            || self.actions_out_of_sync()
            || self.actions.iter().enumerate().any(|(at, line)| {
                self.labels(StepField::Action(at))
                    .problem(line, false)
                    .is_some()
            })
        {
            return false;
        }
        self.labels
            .actions
            .resize_with(self.actions.len(), Labels::default);
        self.actions.remove(index);
        self.labels.actions.remove(index);
        true
    }

    pub(super) fn labels_problem(&self) -> Option<String> {
        if self.actions_out_of_sync() {
            return Some("actions changed without updating their labels".to_owned());
        }
        for field in std::iter::once(StepField::Title).chain(self.fields()) {
            if let Some(problem) = self
                .labels(field)
                .problem(self.text(field), field == StepField::Title)
            {
                return Some(format!("{field:?}: {problem}"));
            }
        }
        None
    }
}

impl Guide {
    /// Byte ranges of inserted literal data in the displayed title.
    pub fn title_literal_ranges(&self) -> impl Iterator<Item = Range<usize>> {
        self.title_labels.literals(&self.title)
    }

    /// Byte ranges of inserted literal data in the displayed summary.
    pub fn summary_literal_ranges(&self) -> impl Iterator<Item = Range<usize>> {
        self.summary_labels.literals(&self.summary)
    }

    /// Replace the heading with prose and optional literal data.
    pub fn set_title(&mut self, title: impl Into<GuideText>) {
        (self.title, self.title_labels) = Labels::split(title);
    }

    /// Replace the description with prose and optional literal data.
    pub fn set_summary(&mut self, summary: impl Into<GuideText>) {
        (self.summary, self.summary_labels) = Labels::split(summary);
    }
}
