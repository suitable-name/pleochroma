//! Project the authored edits once per overlay. Matches always refer to the current
//! visible field. The model updates the annotations every time the field changes.

use super::{GuideStep, StepField, TextEdit};
use crate::guide::{GuideText, control_names, label::marks_problem};
use std::ops::Range;

pub(super) fn valid_heading(text: &str, location: &str, problems: &mut Vec<String>) -> bool {
    if let Some(problem) = marks_problem(text) {
        problems.push(format!("{location}: {problem}"));
    } else if control_names(text).next().is_some() {
        problems.push(format!(
            "{location}: control names are not allowed in titles or summaries"
        ));
    } else {
        return true;
    }
    false
}

/// What the edits of one step have written so far, over every pass, and the later edits that
/// matched it.
///
/// Spans are byte ranges of the visible text, the text the edits match against, so markup
/// never hides a dependency and one step's text never stands for another's.
#[derive(Clone, Default)]
pub(super) struct Written {
    spans: Vec<(StepField, Range<usize>)>,
    /// One message for each match that reached into text an earlier edit wrote.
    pub(super) dependencies: Vec<String>,
}

impl Written {
    fn reaches(&self, field: StepField, range: &Range<usize>) -> bool {
        self.spans
            .iter()
            .any(|(at, span)| *at == field && overlap(span, range))
    }

    /// Records that `range` of `field` now holds `len` bytes an edit wrote. A deletion
    /// leaves an empty span, which a later match across the seam reaches.
    pub(super) fn wrote(&mut self, field: StepField, range: &Range<usize>, len: usize) {
        let mut joined = range.clone();
        self.spans.retain(|(at, span)| {
            let joins = *at == field && overlap(span, range);
            if joins {
                joined.start = joined.start.min(span.start);
                joined.end = joined.end.max(span.end);
            }
            !joins
        });
        // Spans that start after the replaced bytes move with the change in length.
        let replaced_end = range.end;
        for (at, span) in &mut self.spans {
            if *at == field && span.start >= replaced_end {
                *span = span.start - range.len() + len..span.end - range.len() + len;
            }
        }
        self.spans
            .push((field, joined.start..joined.end - range.len() + len));
    }

    /// Follows the removal of action `index`: the later actions move up.
    fn removed_action(&mut self, index: usize) {
        self.spans.retain(|(at, _)| *at != StepField::Action(index));
        for (at, _) in &mut self.spans {
            if let StepField::Action(later) = at
                && *later > index
            {
                *later -= 1;
            }
        }
    }
}

const fn overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

enum Kind {
    Line,
    Sub,
    Drop,
    // Expected byte range of the name relative to the start of the fragment.
    Material(Range<usize>),
}

pub(super) struct Edit<'a> {
    source: &'a TextEdit,
    kind: Kind,
    find: GuideText,
    with: GuideText,
    matched: bool,
}

impl<'a> Edit<'a> {
    fn prepare(source: &'a TextEdit, location: &str, problems: &mut Vec<String>) -> Option<Self> {
        let (kind, find, with) = match source {
            TextEdit::Line { from, to } => (Kind::Line, from, Some(to)),
            TextEdit::Sub { find, with } => (Kind::Sub, find, Some(with)),
            TextEdit::Drop { line } => (Kind::Drop, line, None),
            TextEdit::Material { material } => {
                let prefix = "Set [[Material]] to ";
                let suffix = ", then click [[Apply Material]].";
                for part in [prefix, suffix] {
                    if let Some(problem) = marks_problem(part) {
                        problems.push(format!(
                            "{location}: {} replacement: {problem}",
                            source.describe()
                        ));
                        return None;
                    }
                }
                let mut start = GuideText::from(prefix);
                let left = start.as_str().len();
                start.push(GuideText::literal(material));
                return Some(Self {
                    source,
                    kind: Kind::Material(left..start.as_str().len()),
                    find: start.clone().then(". It applies at once."),
                    with: start.then(suffix),
                    matched: false,
                });
            }
        };
        let mut valid = true;
        for (part, text) in [("find", Some(find)), ("replacement", with)] {
            if let Some(problem) = text.and_then(|s| marks_problem(s)) {
                problems.push(format!(
                    "{location}: {} {part}: {problem}",
                    source.describe()
                ));
                valid = false;
            }
        }
        valid.then(|| Self {
            source,
            kind,
            find: GuideText::from(find),
            with: with.map_or_else(GuideText::default, GuideText::from),
            matched: false,
        })
    }

    fn ranges(
        &mut self,
        step: &GuideStep,
        field: StepField,
        guide_id: &str,
        problems: &mut Vec<String>,
    ) -> Vec<Range<usize>> {
        let text = step.text(field);
        let find = self.find.as_str();
        match self.kind {
            Kind::Drop
                if !matches!(
                    field,
                    StepField::Action(_) | StepField::Check | StepField::Why
                ) =>
            {
                return Vec::new();
            }
            Kind::Drop | Kind::Line => {
                let whole = 0..text.len();
                return (text == find && !step.has_literal(field, whole.clone()))
                    .then_some(whole)
                    .into_iter()
                    .collect();
            }
            Kind::Sub | Kind::Material(_) => {}
        }
        let Some(first) = find.chars().next() else {
            return Vec::new();
        };
        let mut ranges = Vec::new();
        let mut next = 0;
        let mut at = 0;
        while let Some(offset) = text[at..].find(find) {
            let start = at + offset;
            let range = start..start + find.len();
            // Examine overlapping hits too. Otherwise a literal suffix can hide
            // an authored match, or a legal match can hide a split control.
            at = start + first.len_utf8();
            if step.control_ranges(field).any(|control| {
                [range.start, range.end]
                    .into_iter()
                    .any(|edge| control.start < edge && edge < control.end)
            }) {
                self.matched = true;
                self.report(
                    step,
                    field,
                    guide_id,
                    &range,
                    "edit splits a control name",
                    problems,
                );
                continue;
            }
            if step.has_literal(field, range.clone()) {
                let Kind::Material(expected) = &self.kind else {
                    continue;
                };
                let literal = start + expected.start..start + expected.end;
                if !step
                    .literal_ranges(field)
                    .filter(|data| data.start < range.end && range.start < data.end)
                    .eq([literal])
                {
                    self.matched = true;
                    self.report(
                        step,
                        field,
                        guide_id,
                        &range,
                        "wrong material literal span",
                        problems,
                    );
                    continue;
                }
            }
            if start >= next {
                next = range.end;
                ranges.push(range);
            }
        }
        ranges
    }

    fn report(
        &self,
        step: &GuideStep,
        field: StepField,
        guide_id: &str,
        range: &Range<usize>,
        problem: &str,
        problems: &mut Vec<String>,
    ) {
        problems.push(format!(
            "{guide_id} / {:?} {field:?} {range:?}: {}: {problem}",
            step.title,
            self.source.describe()
        ));
    }
}

pub(super) fn prepare<'a>(
    edits: &'a [TextEdit],
    location: &str,
    problems: &mut Vec<String>,
) -> Vec<Edit<'a>> {
    edits
        .iter()
        .filter_map(|edit| Edit::prepare(edit, location, problems))
        .collect()
}

pub(super) fn report_missing(edits: &[Edit<'_>], location: &str, problems: &mut Vec<String>) {
    for edit in edits {
        if !edit.matched {
            problems.push(format!(
                "{location}: {} matched nothing",
                edit.source.describe()
            ));
        }
    }
}

pub(super) fn edit_step(
    step: &mut GuideStep,
    edits: &mut [Edit<'_>],
    guide_id: &str,
    written: &mut Written,
    problems: &mut Vec<String>,
) {
    for edit in edits {
        let mut drop_actions = Vec::new();
        for field in step.fields() {
            let ranges = edit.ranges(step, field, guide_id, problems);
            for range in ranges.into_iter().rev() {
                edit.matched = true;
                if written.reaches(field, &range) {
                    written.dependencies.push(format!(
                        "{guide_id} / {:?} {field:?}: {}: matched text an earlier edit wrote",
                        step.title,
                        edit.source.describe()
                    ));
                }
                if let (Kind::Drop, StepField::Action(index)) = (&edit.kind, field) {
                    drop_actions.push(index);
                    continue;
                }
                match step.replace_range(field, range.clone(), edit.with.clone()) {
                    Ok(()) => written.wrote(field, &range, edit.with.as_str().len()),
                    Err(problem) => {
                        edit.report(step, field, guide_id, &range, &problem, problems);
                    }
                }
            }
        }
        for index in drop_actions.into_iter().rev() {
            if step.remove_action(index) {
                written.removed_action(index);
            } else {
                problems.push(format!(
                    "{guide_id} / {:?}: cannot drop action {index}",
                    step.title
                ));
            }
        }
    }
}
