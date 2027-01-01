use super::*;
use crate::long_jobs::LongJob;

#[test]
fn a_ready_state_passes_every_check_except_the_opposite_interface_ones() {
    let state = CommandState::ready();
    // `ready()` is the Advanced interface, with nothing running as busy: the Simple-only
    // check is the one that must fail.
    assert_eq!(
        Check::SimpleInterfaceOn.verdict(&state),
        Err("Already using the Advanced interface".into())
    );
    for check in [
        Check::AdvancedShown,
        Check::LibraryOpen,
        Check::NoQuestion,
        Check::NoDialog,
        Check::CuttingReady,
        Check::PanelReachable,
        Check::BuildIdle,
        Check::Editor,
        Check::Design,
        Check::TierSelected,
        Check::FlatTierSelected,
        Check::CanUndo,
        Check::CanRedo,
        Check::CanStart(LongJob::Solve),
        Check::SolveRunning,
        Check::DeepSolveRunning,
        Check::OptimizeRunning,
        Check::DeepSolveAvailable,
        Check::OptimizeAvailable,
        Check::HasSnapshot,
        Check::HasLastSaved,
        Check::LibrarySelected,
        Check::CanStart(LongJob::PreviewBatch),
        Check::CanStart(LongJob::TiltBatch),
        Check::HasJobs,
        Check::JobViewShown,
        Check::JobViewCanUpdate,
        Check::CanQueueCheckSet,
        Check::EditorDesignShown,
        Check::NotDiagramView,
        Check::NotCleanPicture,
        Check::SolidTab,
        Check::BaselineSet,
        Check::AdvancedInterfaceOn,
        Check::InstructionsReady,
        Check::LibraryIsLocal,
    ] {
        assert_eq!(check.verdict(&state), Ok(()), "{check:?}");
    }
}

#[test]
fn every_requirement_names_a_reason_when_it_fails() {
    let empty = CommandState::default();
    for check in [
        Check::Editor,
        Check::Design,
        Check::TierSelected,
        Check::FlatTierSelected,
        Check::CanUndo,
        Check::CanRedo,
        Check::SolveRunning,
        Check::DeepSolveRunning,
        Check::OptimizeRunning,
        Check::DeepSolveAvailable,
        Check::OptimizeAvailable,
        Check::HasSnapshot,
        Check::HasLastSaved,
        Check::LibrarySelected,
        Check::HasJobs,
        Check::JobViewShown,
        Check::JobViewCanUpdate,
        Check::CanQueueCheckSet,
        Check::EditorDesignShown,
        Check::SolidTab,
        Check::BaselineSet,
        Check::SimpleInterfaceOn,
        Check::Guide(GuideGroup::Advanced),
        Check::AdvancedShown,
        Check::LibraryOpen,
        Check::CuttingReady,
        Check::PanelReachable,
    ] {
        let reason = check.verdict(&empty).unwrap_err();
        assert!(!reason.is_empty(), "{check:?}");
    }
}

/// Pins `Check::FlatTierSelected`: its sentence without the fact, nothing with it.
#[test]
fn a_concave_selection_gives_its_reason() {
    let concave = CommandState::ready().with(Fact::FlatTierSelected, false);
    assert_eq!(
        Check::FlatTierSelected.verdict(&concave),
        Err("A concave tier cannot be split or merged".into())
    );
    assert_eq!(
        Check::FlatTierSelected.verdict(&CommandState::ready()),
        Ok(())
    );
}

/// Pins `Check::InstructionsReady` and `Check::LibraryIsLocal`: each with its sentence, and
/// passing.
#[test]
fn the_instructions_and_local_library_checks_give_their_reasons() {
    let unsolved = CommandState::ready().with(Fact::InstructionsReady, false);
    assert_eq!(
        Check::InstructionsReady.verdict(&unsolved),
        Err("Solve the design first".into())
    );
    let remote = CommandState::ready().with(Fact::LibraryIsRemote, true);
    assert_eq!(
        Check::LibraryIsLocal.verdict(&remote),
        Err("Switch to the local library first".into())
    );
    let ready = CommandState::ready();
    assert_eq!(Check::InstructionsReady.verdict(&ready), Ok(()));
    assert_eq!(Check::LibraryIsLocal.verdict(&ready), Ok(()));
}

/// Pins `Check::BatchHidden`: the fact off and on.
#[test]
fn the_hidden_batch_command_is_there_only_while_a_batch_is_hidden() {
    let none = CommandState::ready().with(Fact::BatchHidden, false);
    assert_eq!(
        Check::BatchHidden.verdict(&none),
        Err("No hidden library batch".into())
    );
    assert_eq!(Check::BatchHidden.verdict(&CommandState::ready()), Ok(()));
}

/// Pins `Check::CanStart`: free, blocked with the running job's own reason, and a job of
/// another group.
#[test]
fn a_job_that_may_not_start_gives_its_wait_reason() {
    let optimizing = CommandState::ready().with_running(vec![LongJob::Optimize]);
    assert_eq!(
        Check::CanStart(LongJob::AngleSweep).verdict(&optimizing),
        Err("Wait for Optimize to finish".into())
    );
    assert_eq!(
        Check::CanStart(LongJob::PreviewBatch).verdict(&optimizing),
        Ok(())
    );
    assert_eq!(
        Check::CanStart(LongJob::AngleSweep).verdict(&CommandState::ready()),
        Ok(())
    );
}

#[test]
fn a_guide_lock_says_so_and_names_no_other_reason() {
    for group in GuideGroup::ALL {
        let locked = CommandState::ready().with(Fact::Allows(group), false);
        assert_eq!(
            Check::Guide(group).verdict(&locked),
            Err(LOCKED_BY_GUIDE.into()),
            "{group:?}"
        );
        assert_eq!(Check::Guide(group).verdict(&CommandState::ready()), Ok(()));
    }
}

#[test]
fn the_first_failing_check_gives_the_reason() {
    let state = CommandState::ready()
        .with(Fact::Allows(GuideGroup::Advanced), false)
        .with(Fact::Design, false);
    // The guide comes first in the list, so its lock wins over the missing design.
    let checks = [Check::Guide(GuideGroup::Advanced), Check::Design];
    assert_eq!(first_failure(&checks, &state), Err(LOCKED_BY_GUIDE.into()));
    // Without the lock the missing design is the reason.
    let unlocked = state.with(Fact::Allows(GuideGroup::Advanced), true);
    assert_eq!(
        first_failure(&checks, &unlocked),
        Err("Open or create a design first".into())
    );
    assert_eq!(first_failure(&[], &CommandState::default()), Ok(()));
}

#[test]
fn a_library_design_on_the_picture_blocks_the_designing_checks() {
    let library = CommandState::ready().with(Fact::EditorDesignShown, false);
    assert_eq!(
        Check::EditorDesignShown.verdict(&library),
        Err("Go back to your own design first".into())
    );
}

#[test]
fn the_diagram_view_blocks_the_viewport_only_commands() {
    let diagram = CommandState::ready().with(Fact::DiagramView, true);
    assert_eq!(
        Check::NotDiagramView.verdict(&diagram),
        Err("Leave the Diagram view first".into())
    );
}

#[test]
fn a_clean_picture_blocks_the_viewport_only_commands() {
    let clean = CommandState::ready().with(Fact::CleanPicture, true);
    assert_eq!(
        Check::NotCleanPicture.verdict(&clean),
        Err("Select Solid in the view switch first".into())
    );
    let shaded = CommandState::ready().with(Fact::CleanPicture, false);
    assert_eq!(Check::NotCleanPicture.verdict(&shaded), Ok(()));
}

#[test]
fn the_solid_tab_and_baseline_checks_give_their_reasons() {
    let missing_solid = CommandState::ready().with(Fact::SolidTab, false);
    assert_eq!(
        Check::SolidTab.verdict(&missing_solid),
        Err("Open the Solid tab first".into())
    );
    let no_baseline = CommandState::ready().with(Fact::BaselineSet, false);
    assert_eq!(
        Check::BaselineSet.verdict(&no_baseline),
        Err("Press Set as Baseline first.".into())
    );
    assert_eq!(Check::SolidTab.verdict(&CommandState::ready()), Ok(()));
    assert_eq!(Check::BaselineSet.verdict(&CommandState::ready()), Ok(()));
}

#[test]
fn the_interface_switch_checks_follow_the_current_mode() {
    let simple = CommandState::ready().with(Fact::SimpleInterface, true);
    assert_eq!(Check::SimpleInterfaceOn.verdict(&simple), Ok(()));
    assert_eq!(
        Check::AdvancedInterfaceOn.verdict(&simple),
        Err("Already using the Simple interface".into())
    );
}

/// The three checks with a sentence of the editor's own prefer it, and no other check does.
#[test]
fn a_reason_is_the_editors_own_sentence() {
    for (check, fact, sentence, fixed) in [
        (
            Check::OptimizeAvailable,
            Fact::OptimizeAvailable,
            "Every tier is anchored",
            "Needs at least one free tier",
        ),
        (
            Check::DeepSolveAvailable,
            Fact::DeepSolveAvailable,
            "Type a table width first",
            "Needs a library design with printed proportions",
        ),
        (
            Check::CuttingReady,
            Fact::CuttingReady,
            "Solve the design first",
            "There is nothing to cut yet",
        ),
    ] {
        let mut state = CommandState::ready().with(fact, false);
        assert_eq!(check.verdict(&state), Err(fixed.into()), "{check:?}");
        state.explain(fact, sentence);
        assert_eq!(check.verdict(&state), Err(sentence.into()), "{check:?}");
        state.explain(fact, "");
        assert_eq!(check.verdict(&state), Err(fixed.into()), "{check:?}");
    }
    let mut state = CommandState::ready().with(Fact::Design, false);
    state.explain(Fact::Design, "x");
    assert_eq!(
        Check::Design.verdict(&state),
        Err("Open or create a design first".into())
    );
    let mut state = CommandState::ready().with(Fact::OptimizeAvailable, true);
    state.explain(Fact::OptimizeAvailable, "Every tier is anchored");
    assert_eq!(Check::OptimizeAvailable.verdict(&state), Ok(()));
}

/// The verdict of the advanced check with its fact off and on.
#[test]
fn a_command_of_the_advanced_interface_says_so() {
    let simple = CommandState::ready().with(Fact::AdvancedShown, false);
    assert_eq!(
        Check::AdvancedShown.verdict(&simple),
        Err("Switch to the Advanced interface first".into())
    );
    assert_eq!(Check::AdvancedShown.verdict(&CommandState::ready()), Ok(()));
}
