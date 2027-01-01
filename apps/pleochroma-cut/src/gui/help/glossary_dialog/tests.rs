use super::*;
use super::super::{
    manual, topics,
    viewer::shown_state,
};
use crate::{ManualState, MessageModel};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::help::markdown::parse_chapter;
use slint::{Model, ModelRc, VecModel};

#[test]
fn a_glossary_row_reads_its_explanation() {
    let chapter = parse_chapter("**Tier** \u{2014} A **ring** of [facets](a.md).");
    let entries = terms::parse_glossary(&chapter);
    let entry = entries.first().expect("the entry is read");
    assert_eq!(glossary_row(entry).words, "A ring of facets.");
}

/// The rows the dialog lists for `query` of the manual's glossary.
fn rows_for(query: &str) -> ModelRc<GlossaryRow> {
    let picked: Vec<GlossaryRow> = glossary_plan(Some(glossary::entries()), query)
        .rows
        .iter()
        .map(|&at| rows()[at].clone())
        .collect();
    ModelRc::new(VecModel::from(picked))
}

#[test]
fn glossary_rows_follow_the_filter() {
    let all = rows_for("");
    assert_eq!(all.row_count(), glossary::entries().len());
    let tier = rows_for("tier");
    assert_eq!(
        tier.row_data(0).map(|row| row.term.to_string()),
        Some("Tier".to_owned())
    );
    assert_eq!(rows_for("zzzzqqqq").row_count(), 0);
}

#[test]
fn typing_parses_no_glossary_text_again() {
    let entries = glossary::entries();
    let store = rows();
    assert_eq!(store.len(), entries.len());
    for (row, entry) in store.iter().zip(entries) {
        assert_eq!(row.term, entry.term.as_str());
    }
    for query in ["", "t", "tier", "zzzzqqqq"] {
        let plan = glossary_plan(Some(entries), query);
        assert_eq!(plan.rows, terms::filter_indices(entries, query), "{query:?}");
    }
    let count = |query: &str| glossary_plan(Some(entries), query).rows.len();
    assert_eq!(count(""), entries.len());
    assert!(count("t") > 0);
    assert!(count("tier") < entries.len());
    let first = glossary_plan(Some(entries), "tier").rows[0];
    assert_eq!(store[first].term, "Tier");
    assert_eq!(count("zzzzqqqq"), 0);
    assert_eq!(ROWS.builds(), 1);
}

#[test]
fn a_row_that_stays_keeps_its_element() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let model = ui.global::<HelpModel>();
        let total = rows().len();
        apply_glossary(&ui, "");
        let before = model.get_glossary_rows();

        apply_glossary(&ui, "tier");
        assert_eq!(model.get_glossary_rows(), before);
        assert_eq!(
            before.row_data(0).map(|row| row.term.to_string()),
            Some("Tier".to_owned())
        );
        apply_glossary(&ui, "");
        assert_eq!(model.get_glossary_rows(), before);
        assert_eq!(before.row_count(), total);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn typing_never_changes_the_state_of_the_glossary() {
    let entries = glossary::entries();
    let unread = glossary_plan(None, "tier");
    assert_eq!((unread.total, unread.rows.len()), (0, 0));
    let all = glossary_plan(Some(entries), "");
    assert_eq!((all.total, all.rows.len()), (entries.len(), entries.len()));
    let filtered = glossary_plan(Some(entries), "tier");
    assert_eq!(filtered.total, entries.len(), "the total ignores the filter");
    assert!(filtered.rows.len() < filtered.total);

    assert_eq!(
        [
            BuildState::Unread,
            BuildState::Building,
            BuildState::Ready,
            BuildState::Failed
        ]
        .map(shown_state),
        [
            ManualState::Loading,
            ManualState::Loading,
            ManualState::Ready,
            ManualState::Failed
        ]
    );

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let model = ui.global::<HelpModel>();
        push_state(&model, BuildState::Failed);
        apply_glossary(&ui, "t");
        assert_eq!(model.get_manual_state(), ManualState::Failed);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_failed_build_is_told_only_by_an_open_glossary() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        messages::install(&ui);
        let model = ui.global::<HelpModel>();
        let message = ui.global::<MessageModel>();

        glossary_settled(&ui, BuildState::Building, "tiers");
        assert_eq!(message.get_text(), "");

        assert!(!model.get_glossary_open());
        glossary_settled(&ui, BuildState::Failed, "tiers");
        assert_eq!(model.get_manual_state(), ManualState::Failed);
        assert_eq!(message.get_text(), "");

        model.set_glossary_open(true);
        glossary_settled(&ui, BuildState::Failed, "tiers");
        assert_eq!(message.get_text(), GLOSSARY_UNAVAILABLE);
        assert_eq!(message.get_kind(), "error");
        assert_eq!(model.get_manual_state(), ManualState::Failed);

        let _ = rows();
        let other = MainWindow::new().expect("another main window");
        messages::install(&other);
        let ready = other.global::<HelpModel>();
        assert!(!ready.get_glossary_open());
        ready.set_glossary_query("tiers".into());
        glossary_settled(&other, BuildState::Ready, "tiers");
        assert_eq!(ready.get_manual_state(), ManualState::Ready);
        assert_eq!(other.global::<MessageModel>().get_text(), "");
        assert_eq!(ready.get_glossary_query(), "Tier");
        assert_eq!(
            ready
                .get_glossary_rows()
                .row_data(0)
                .map(|row| row.term.to_string()),
            Some("Tier".to_owned())
        );
        crate::gui::window_local::release_all();
    });
}

/// A dialog opened on an alias (`tiers`) before the glossary was built maps it to the
/// glossary's spelling once the build is done, but only while the box was not edited meanwhile.
#[test]
fn an_alias_opened_before_the_build_is_mapped_once_unless_edited() {
    let entries = glossary::entries();
    let alias = entries
        .iter()
        .find_map(|entry| {
            let spelled = entry.term.to_lowercase();
            (terms::lookup_in(entries, &spelled).is_some() && spelled != entry.term)
                .then_some(spelled)
        })
        .expect("a term with a lower-case spelling");
    let canonical = glossary_query(Some(entries), &alias);
    assert_ne!(canonical, alias, "the glossary has its own spelling");
    assert_eq!(glossary_query(None, &format!(" {alias} ")), alias);
    assert_eq!(
        settled_glossary_query(Some(entries), &alias, &alias),
        canonical
    );
    assert_eq!(
        settled_glossary_query(Some(entries), &alias, "my own words"),
        "my own words"
    );
}

/// The glossary chapter of a small manual, through the desktop's own steps: the chapter choice
/// (`glossary::entries_of`), the dialog's list and filter and its alias mapping. The terms, their
/// order and the matched rows are written out by hand; the chapter citation stays, the desktop
/// opens chapters. Fails when the desktop parses, matches or orders the terms its own way, or
/// strips the citation.
#[test]
fn the_desktop_dialog_reads_a_manual_glossary_through_the_shared_rules() {
    let chapter = manual::ManualChapter::from_source(
        topics::GLOSSARY,
        "# Glossary\n\n**A note on things.** More words follow.\n\n\
         **Anchor** \u{2014} A tier with a stated scale (Chapter 4).\n\n\
         **Detach / Reattach** - The toggle.\n\n\
         **Tier** \u{2014} One row of the cutting instructions.\n\n\
         **Pinned tier** \u{2014} A tier with a fixed depth.\n",
    );
    let other = manual::ManualChapter::from_source("README", "**Not** \u{2014} a term.\n");
    let entries = glossary::entries_of(&[other, chapter]);

    let names = |query: &str| -> Vec<String> {
        glossary_plan(Some(&entries), query)
            .rows
            .iter()
            .map(|&at| glossary_row(&entries[at]).term.to_string())
            .collect()
    };
    assert_eq!(
        names(""),
        ["Anchor", "Detach / Reattach", "Tier", "Pinned tier"]
    );
    // The exact name, then a name containing it, then an explanation mentioning it.
    assert_eq!(names("tier"), ["Tier", "Pinned tier", "Anchor"]);
    assert_eq!(glossary_query(Some(&entries), "tiers"), "Tier");
    assert_eq!(
        glossary_query(Some(&entries), "reattach"),
        "Detach / Reattach"
    );
    assert_eq!(entries[0].plain, "A tier with a stated scale (Chapter 4).");
}
