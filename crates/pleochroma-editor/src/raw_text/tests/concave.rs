//! The generated groove lines describe geometry that cannot be changed in the text editor.

use super::{FIXTURE, design_from_asc_text, fixture, groove};
use crate::{
    raw_text::{
        ApplyPlan, TextBase, apply_plan,
        view::{Outcome, PanelView, evaluate_base, panel_view},
    },
    session::EditorSession,
};
use pleochroma_cut_core::{Design, Edit, History, ScheduleState};

fn with_groove() -> (Design, TextBase) {
    let mut design = fixture();
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: groove(),
        })
        .expect("the groove adds");
    let solved = design.solve().expect("the fixture solves");
    let base = TextBase::generate(&design, &solved, &[]).expect("the design writes");
    (design, base)
}

fn groove_record(text: &str) -> &str {
    let line = text
        .split_inclusive('\n')
        .find(|line| line.starts_with("F Groove "))
        .expect("the generated groove facet line");
    assert!(line.ends_with("0 24  [concave tier]\n"), "{line}");
    line
}

fn edit_groove(text: &str) -> String {
    let record = groove_record(text);
    text.replacen(record, &record.replace("0 24", "0 25"), 1)
}

fn preview(design: &Design, base: &TextBase, edited: &str) -> (ApplyPlan, PanelView) {
    assert_ne!(edited, base.text());
    let outcome = evaluate_base(design, base, edited, &[]);
    let panel = panel_view(&outcome);
    let Outcome::Plan(plan) = outcome else {
        panic!("expected an edit plan, got {panel:?}");
    };
    (*plan, panel)
}

fn assert_notice(panel: &PanelView) {
    assert!(
        panel.lost.iter().any(|line| {
            let text = line.to_ascii_lowercase();
            text.contains("concave") && text.contains("ignored")
        }),
        "the dialog must explain why the groove stays unchanged: {panel:?}"
    );
}

fn assert_ignored(design: &Design, base: &TextBase, edited: &str) {
    let (plan, panel) = preview(design, base, edited);
    assert_eq!(plan.state.meta.footnotes, ["Hand cut only"]);
    assert_eq!(plan.state, ScheduleState::of(design));
    assert!(plan.is_noop());
    assert_eq!(plan.report.changed, [] as [String; 0]);
    assert_eq!(
        plan.report.lost,
        [
            "Changes to generated concave tier footnotes are ignored. The concave tiers stay unchanged."
        ]
    );
    assert!(!panel.can_apply);
    assert_notice(&panel);

    let mut session = EditorSession::with_history(design.clone(), History::new());
    assert_eq!(apply_plan(&mut session, plan).expect("no-op"), None);
    assert_eq!(session.design.concave_tiers, [groove()]);
    assert_eq!(session.design.concave_tier_ids, design.concave_tier_ids);
    assert_eq!(&session.design, design);
    assert!(!session.history().can_undo());
    assert!(!session.is_dirty());
}

#[test]
fn editing_a_marked_groove_index_is_an_explained_noop() {
    let (design, base) = with_groove();
    assert_ignored(&design, &base, &edit_groove(base.text()));
}

#[test]
fn deleting_the_marked_groove_record_is_an_explained_noop() {
    let (design, base) = with_groove();
    let edited = base.text().replacen(groove_record(base.text()), "", 1);
    assert_ignored(&design, &base, &edited);
}

#[test]
fn deleting_the_concave_footnotes_does_not_remove_the_concave_tier_and_says_so() {
    let (design, base) = with_groove();
    let mut edited = String::new();
    let mut removed = Vec::new();
    for line in base.text().split_inclusive('\n') {
        if line.starts_with("F ") && line.ends_with("  [concave tier]\n") {
            removed.push(line);
        } else {
            edited.push_str(line);
        }
    }
    assert_eq!(removed.len(), 2, "{removed:?}");
    assert!(removed.contains(&groove_record(base.text())));
    assert!(!edited.contains("[concave tier]"));
    assert_ignored(&design, &base, &edited);
}

#[test]
fn only_the_header_applies_and_undoes_alongside_a_groove_edit() {
    let (design, base) = with_groove();
    let edited = edit_groove(base.text()).replace("H Test stone", "H New title");
    let (plan, panel) = preview(&design, &base, &edited);
    let mut expected = design.clone();
    expected.meta.headers = vec!["New title".to_owned()];
    assert_eq!(plan.state, ScheduleState::of(&expected));
    assert!(panel.can_apply);
    assert_eq!(panel.changed, ["The header lines change."]);
    assert_notice(&panel);

    let mut session = EditorSession::with_history(design.clone(), History::new());
    apply_plan(&mut session, plan)
        .expect("accepted")
        .expect("the header changes");
    assert_eq!(session.design, expected);
    assert_eq!(session.design.concave_tier_ids, design.concave_tier_ids);
    assert_eq!(session.history().len_undo(), 1);
    assert!(session.undo().expect("undo the header").is_some());
    assert_eq!(session.design, design);
    assert_eq!(session.design.concave_tier_ids, design.concave_tier_ids);
}

#[test]
fn ordinary_prose_can_mention_the_marker_without_a_warning() {
    let (design, base) = with_groove();
    let edited = base.text().replace(
        "F Hand cut only",
        "F Read [concave tier] carefully\nF See [concave tier]",
    );
    let (plan, panel) = preview(&design, &base, &edited);
    assert!(panel.can_apply);
    assert!(panel.lost.is_empty(), "{panel:?}");
    assert_eq!(
        plan.state.meta.footnotes,
        ["Read [concave tier] carefully", "See [concave tier]"]
    );
}

#[test]
fn a_flat_import_keeps_the_only_copy_of_a_marked_note() {
    let asc = format!("{FIXTURE}F Groove  -40.00  0 24  [concave tier]\n");
    let design = design_from_asc_text("flat.asc", &asc, None)
        .expect("the flat export imports")
        .design;
    assert_eq!(
        design.concave_tiers,
        [] as [pleochroma_cut_core::design::ConcaveTier; 0]
    );
    let solved = design.solve().expect("the fixture solves");
    let base = TextBase::generate(&design, &solved, &[]).expect("the design writes");
    let edited = base.text().replace("F Hand cut only", "F Polish slowly");
    let (plan, panel) = preview(&design, &base, &edited);
    assert!(panel.can_apply);
    assert!(panel.lost.is_empty(), "{panel:?}");
    let mut session = EditorSession::with_history(design, History::new());
    apply_plan(&mut session, plan)
        .expect("accepted")
        .expect("the ordinary note changes");
    assert_eq!(
        session.design.meta.footnotes,
        ["Polish slowly", "Groove  -40.00  0 24  [concave tier]"]
    );
}
