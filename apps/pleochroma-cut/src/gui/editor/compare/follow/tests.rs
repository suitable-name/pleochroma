use super::*;
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, History, PreformSpec, ScheduleMeta,
};
use pleochroma_editor::{EditorSession, compare_view::origins::Reference};

fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

fn session() -> EditorSession {
    EditorSession::with_history(brilliant(), History::new())
}

fn edit(session: &mut EditorSession) {
    session
        .apply(Edit::SetPreformYOffset { y_offset: 0.1 })
        .expect("the edit applies");
}

/// Every kind of entry: the Baseline, a pair with the open design on either side, a pair of
/// two fixed designs, and the two panes.
fn entries() -> [Entry; 6] {
    let fixed = || VariantSide::fixed(brilliant(), "Trial 3".to_owned());
    let pair = |first, second| Entry::Pair(Box::new([first, second]));
    [
        Entry::Baseline,
        pair(VariantSide::open_design(), fixed()),
        pair(fixed(), VariantSide::open_design()),
        pair(fixed(), fixed()),
        Entry::Retarget,
        Entry::Optimize(Reference::Current),
    ]
}

/// The step of each entry, built from `basis` at Baseline epoch 4.
fn steps(basis: &ResultBasis, now: &HistoryDesignId, baseline: u64) -> [Step; 6] {
    entries().map(|entry| {
        let follow = Follow {
            entry,
            basis: basis.clone(),
            baseline: 4,
        };
        step(&follow, now, baseline)
    })
}

#[test]
fn a_window_comparison_follows_its_own_document() {
    use Step::{Close, Keep, Rebuild};
    let mut open = session();
    let first = ResultBasis::of(&open);
    let now = |session: &EditorSession| session.current_design_id();

    let same = [Keep; 6];
    assert_eq!(steps(&first, &now(&open), 4), same, "unchanged");
    edit(&mut open);
    let moved = [Rebuild, Rebuild, Rebuild, Keep, Keep, Keep];
    assert_eq!(steps(&first, &now(&open), 4), moved, "one edit");
    let both = steps(&first, &now(&open), 5);
    assert_eq!(both[0], Rebuild, "an edit and a new Baseline");

    let after_edit = ResultBasis::of(&open);
    open.undo().expect("the edit can be undone");
    assert_eq!(steps(&first, &now(&open), 4), same, "edit and undo");
    assert_eq!(steps(&after_edit, &now(&open), 4), moved, "undo alone");
    let new_baseline = [Rebuild, Keep, Keep, Keep, Keep, Keep];
    assert_eq!(steps(&first, &now(&open), 5), new_baseline, "a new Baseline");

    let other = now(&session());
    let another_document = [Rebuild, Close, Close, Close, Keep, Keep];
    assert_eq!(steps(&first, &other, 4), another_document);
}
