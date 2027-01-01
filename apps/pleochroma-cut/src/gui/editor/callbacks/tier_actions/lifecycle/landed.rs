//! What the window does with a design that was read in the background, and the read of a
//! remote design that ends here.

use super::{
    CatalogueLoad, LoadedDesignOutcome, RenderPreviewHandles, apply_loaded_design,
    report_load_failure,
};
use crate::{
    MainWindow,
    bridge::library::{client::LibrarySession, mirror::MirrorHandle},
    gui::{
        background::{Lost, run_in_background, settled},
        editor::{landing::Landing, loading},
        library::remote::{ShownVersion, read_remote_entry},
    },
    settings::WorkerSettings,
};
use pleochroma_vault::model::entry::FullDiagramRecord;

/// What the window does with a design that was read in the background.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Landed<S, T> {
    /// Nobody waits for it: another design, another library or another load took over.
    Dropped,
    /// It could not be read; the sentence says why.
    Failed(String),
    /// It was read and is still wanted.
    Loaded(S, T),
}

/// Decides about the `answer` of a load whose editor state is `live`, `None` when the load is no
/// longer wanted. A load nobody waits for shows no message, a failure included.
pub(super) fn landed<S, T>(
    live: Option<S>,
    answer: Result<Result<T, String>, Lost>,
) -> Landed<S, T> {
    let Some(state) = live else {
        return Landed::Dropped;
    };
    match settled(answer, "The design could not be opened") {
        Ok(value) => Landed::Loaded(state, value),
        Err(sentence) => Landed::Failed(sentence),
    }
}

/// What a design that was read may do when it lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ready {
    /// It replaces the open design.
    Apply,
    /// Nothing happens.
    Dropped,
    /// The row of a library click stays on screen and cannot be edited.
    ViewOnly,
    /// The cutter is asked what to do with the unsaved changes.
    AskUnsaved,
}

/// What a load may do: `drained` says whether the waiting edits were settled, `still_selected`
/// whether the row that was asked for is selected, `edited` whether the design was changed
/// while the load ran. Only a load by a click on a library row depends on the selection.
pub(super) const fn readiness(
    drained: bool,
    landing: Landing,
    still_selected: bool,
    edited: bool,
) -> Ready {
    let from_selection = matches!(landing, Landing::FromSelection);
    if !drained || (from_selection && !still_selected) {
        Ready::Dropped
    } else if !edited {
        Ready::Apply
    } else if from_selection {
        Ready::ViewOnly
    } else {
        Ready::AskUnsaved
    }
}

/// The read of a remote design: the record with its design files, and what the loader of local
/// designs made of it.
type RemoteDesign = (FullDiagramRecord, loading::AttachedDesign);

/// Loads the design of a remote library entry. The download and the parse run on a worker; only
/// the installation runs here, and only when the load is still wanted and the design was not
/// edited meanwhile.
pub(super) fn load_remote_entry(
    ui: &MainWindow,
    handles: &RenderPreviewHandles<'_>,
    load: CatalogueLoad,
    worker: WorkerSettings,
) {
    let handles = handles.owned();
    let (entry_id, landing) = (load.entry_id, load.landing);
    let remote_id = load.target.request.entry_id;
    let shown = ShownVersion {
        url: load.target.url.to_string(),
        revision: load.target.revision.to_string(),
    };
    run_in_background(
        "remote-design-open",
        ui,
        move || -> Result<RemoteDesign, String> {
            let session = LibrarySession::new(worker, MirrorHandle::new());
            let full = read_remote_entry(&session, remote_id, Some(&shown))?;
            let attached = loading::load_catalogue_design(&full)?;
            Ok((full, attached))
        },
        move |ui: &MainWindow, answer| match landed(load.live_state(ui), answer) {
            Landed::Dropped => {}
            Landed::Failed(sentence) => report_load_failure(ui, &sentence, entry_id, landing),
            Landed::Loaded(state, (full, attached)) => {
                if !load.ready_to_apply(ui, &state) {
                    return;
                }
                // A remote id is no row of the local library, and a remote design keeps the
                // material its own file carries.
                apply_loaded_design(
                    ui,
                    &state,
                    &handles.render_ctx,
                    &handles.preview_state,
                    &handles.solid_last_solved,
                    LoadedDesignOutcome {
                        loaded: attached,
                        printed_proportions: loading::external_proportions_from_full_record(&full),
                        preview_material: None,
                        label: &full.title,
                        source_entry_id: None,
                        library_row: i64::from(entry_id),
                        catalogue_source: None,
                        catalogue_url: None,
                        landing,
                    },
                );
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_landed_design_is_applied_only_when_nothing_was_edited_meanwhile() {
        use Landing::{FromSelection as Click, ShowEditView as Selected};

        for (drained, landing, still_selected, edited, expected) in [
            (false, Selected, true, false, Ready::Dropped),
            (false, Click, true, true, Ready::Dropped),
            (true, Click, false, false, Ready::Dropped),
            (true, Click, false, true, Ready::Dropped),
            (true, Click, true, true, Ready::ViewOnly),
            (true, Click, true, false, Ready::Apply),
            (true, Selected, true, true, Ready::AskUnsaved),
            // Load Selected does not look at the selection.
            (true, Selected, false, true, Ready::AskUnsaved),
            (true, Selected, false, false, Ready::Apply),
            (true, Selected, true, false, Ready::Apply),
        ] {
            assert_eq!(
                readiness(drained, landing, still_selected, edited),
                expected,
                "{drained} {landing:?} {still_selected} {edited}"
            );
        }
    }

    type Answer = Result<Result<i32, String>, Lost>;

    #[test]
    fn an_answer_nobody_waits_for_is_dropped() {
        let decide = |live: Option<&'static str>, answer: Answer| landed(live, answer);
        let refused = || Lost::NotStarted("refused".into());

        assert_eq!(decide(None, Ok(Ok(7))), Landed::Dropped);
        assert_eq!(decide(None, Ok(Err("x".into()))), Landed::Dropped);
        assert_eq!(
            decide(Some("state"), Ok(Ok(7))),
            Landed::Loaded("state", 7)
        );
        assert_eq!(
            decide(Some("state"), Ok(Err("no file".into()))),
            Landed::Failed("no file".into())
        );
        assert_eq!(
            decide(Some("state"), Err(Lost::Panicked)),
            Landed::Failed(
                "The design could not be opened: the work stopped because of an internal error."
                    .into()
            )
        );
        assert_eq!(
            decide(Some("state"), Err(refused())),
            Landed::Failed(refused().sentence("The design could not be opened"))
        );
    }
}
