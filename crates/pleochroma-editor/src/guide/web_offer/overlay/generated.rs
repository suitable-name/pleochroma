//! Build This Design has one id per library entry. Use its bookends and tier
//! goals instead of keying an overlay by user-supplied names. Check each step
//! separately so an edit on one tier cannot hide a stale edit on another.

use super::{
    Goal, Guide, GuideStep, Perform, StepField, TextEdit, Written, edit_step, prepare,
    report_missing,
};
use crate::guide::{GuideCategory, MeetKind, reference_design};
use pleochroma_cut_core::design::ToolMotion;

pub(super) fn adapt(guide: &mut Guide, written: &mut [Written], problems: &mut Vec<String>) {
    // A caller can register a custom guide under a build: id. Only the
    // generator's lessons carry the original design in the comparison goal.
    if guide.category != GuideCategory::BuildThisDesign {
        return;
    }
    if reference_design(guide).is_none() {
        return;
    }
    let [start, tiers @ .., solve, _compare, end] = guide.steps.as_mut_slice() else {
        return;
    };
    let [
        start_written,
        tiers_written @ ..,
        solve_written,
        _,
        end_written,
    ] = written
    else {
        return;
    };
    let id = &guide.id;
    // The browser's new-design and solve instructions follow the worked example.
    apply(
        id,
        start,
        &[TextEdit::line(
            "Choose File > New Design... in the command bar (or in the File menu at the top of the window).",
            "Choose [[File]] > [[New Design...]] (Alt+N).",
        )],
        start_written,
        problems,
    );
    for (tier, written) in tiers.iter_mut().zip(tiers_written) {
        let changes = match &tier.goal {
            Goal::TierMatches { .. } => flat(tier, false, exact(&tier.goal)),
            Goal::All(goals) => flat(tier, true, goals.iter().any(exact)),
            Goal::ConcaveTierMatches { .. } => concave(tier),
            Goal::GearIndexOffset(_) => index_offset(),
            Goal::CheaterOffset { .. } => Vec::new(),
            _ => {
                problems.push(format!("{id} / {:?}: unknown tier step", tier.title));
                continue;
            }
        };
        apply(id, tier, &changes, written, problems);
    }
    apply(
        id,
        solve,
        &[TextEdit::line(
            "Read the status strip at the bottom of the Tiers tab.",
            "Read the status strip at the bottom of the window.",
        )],
        solve_written,
        problems,
    );
    apply(id, end, &closing(), end_written, problems);
}

fn apply(
    id: &str,
    step: &mut GuideStep,
    changes: &[TextEdit],
    written: &mut Written,
    problems: &mut Vec<String>,
) {
    let location = format!("{id} / {:?}", step.title);
    let mut edits = prepare(changes, &location, problems);
    edit_step(step, &mut edits, id, written, problems);
    report_missing(&edits, &location, problems);
}

const fn exact(goal: &Goal) -> bool {
    matches!(
        goal,
        Goal::TierMatches {
            constraint_kind: Some(MeetKind::ExactScale),
            ..
        }
    )
}

// As in data_desktop_ui, the form submits with Add Tier. The desktop names the Meets
// segment and its value field; the browser's form shows the kind's reader label as the
// choice, so the sentence about the Simple interface leaving Scale out does not apply.
fn flat(step: &GuideStep, grouped: bool, has_exact: bool) -> Vec<TextEdit> {
    let mut edits = if grouped {
        vec![TextEdit::sub(
            "and click Add This Tier.",
            "and click [[Add Tier]].",
        )]
    } else {
        vec![TextEdit::line(
            "Click Add This Tier.",
            "Click [[Add Tier]].",
        )]
    };
    edits.extend(meets_edits(step));
    if has_exact {
        edits.push(TextEdit::sub(
            " This step shows the Advanced controls because the Simple interface leaves Scale out of the Meets choices.",
            "",
        ));
    }
    edits
}

// The browser's Meets choice shows the kind's reader label (Unspecified Vertex, Named
// Facet(s), Exact Scale Value), not the desktop's segment and field label; the sentences
// that name the Meets choice follow it. Each edit runs only when the step holds its text, in
// this order, and the texts are carried forward so a later edit sees the earlier ones.
fn meets_edits(step: &GuideStep) -> Vec<TextEdit> {
    const MEETS: [(&str, &str); 6] = [
        (
            "Scale \u{2014} Scale Value: ",
            "[[Exact Scale Value]] \u{2014} ",
        ),
        (
            "Facets \u{2014} Facet Names: ",
            "[[Named Facet(s)]] \u{2014} ",
        ),
        ("Meets: Scale", "Meets: [[Exact Scale Value]]"),
        ("Meets: Facets", "Meets: [[Named Facet(s)]]"),
        ("Meets: Vertex", "Meets: [[Unspecified Vertex]]"),
        ("meets Vertex", "meets [[Unspecified Vertex]]"),
    ];
    let mut texts: Vec<String> = std::iter::once(StepField::Title)
        .chain(step.fields())
        .map(|field| step.text(field).to_owned())
        .collect();
    let mut edits = Vec::new();
    for (find, with) in MEETS {
        if !texts.iter().any(|text| text.contains(find)) {
            continue;
        }
        edits.push(TextEdit::sub(find, with));
        let shown = with.replace("[[", "").replace("]]", "");
        for text in &mut texts {
            *text = text.replace(find, &shown);
        }
    }
    edits
}

// Use the planned stroke. An unnamed concave tier has no Perform recipe, so
// fall back to the authored stroke line, never a name or the cutter's notes.
fn concave(step: &GuideStep) -> Vec<TextEdit> {
    const STROKED: &str = "Stroke: Back and Forth (reciprocating)";
    let stroked = match &step.perform {
        Some(Perform::AddConcaveTier(tier)) => tier.motion == ToolMotion::Reciprocating,
        _ => step.actions.iter().enumerate().any(|(index, action)| {
            step.literal_ranges(StepField::Action(index))
                .next()
                .is_none()
                && action == STROKED
        }),
    };
    vec![
        TextEdit::line(
            "Open the Add Tier menu above the tier table and click Concave Tier.",
            "Click [[+ Add Concave Tier]] in the command bar above the tier table.",
        ),
        if stroked {
            TextEdit::line(STROKED, "Tick Reciprocating.")
        } else {
            TextEdit::line("Stroke: One Way (plunge)", "Leave Reciprocating unticked.")
        },
    ]
}

// The browser's Design Settings holds the same index offset field under its own label. The
// Simple interface hides the row, and the step allows Group::Advanced, so the desktop's
// sentence about the Advanced controls stays true and stays in the lesson.
fn index_offset() -> Vec<TextEdit> {
    vec![
        TextEdit::line(
            "Open Design Settings (the design summary line above the tier table).",
            "Open [[Design Settings]]: click [[Design Settings]] in the dock, or choose [[Design]] \
             > [[Design Settings...]]",
        ),
        TextEdit::sub("Index offset:", "Index offset (teeth):"),
    ]
}

fn closing() -> Vec<TextEdit> {
    vec![
        TextEdit::line(
            "Save your rebuild with Save (Ctrl+S), or keep editing.",
            "Save your rebuild with [[File]] > [[Save Design (.psdd)]], or keep editing.",
        ),
        TextEdit::line(
            "Open the original from the Library any time to look at it again.",
            "To revisit the original, choose [[File]] > [[Library...]], select it and click [[Open Design]].",
        ),
    ]
}
