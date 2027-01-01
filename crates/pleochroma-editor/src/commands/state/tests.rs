use super::*;

#[test]
fn ready_holds_the_ordinary_facts_and_every_guide_group_but_is_not_busy() {
    let ready = CommandState::ready();
    for fact in [
        Fact::Editor,
        Fact::Design,
        Fact::TierSelected,
        Fact::CanUndo,
        Fact::CanRedo,
        Fact::EditView,
        Fact::EditorDesignShown,
        Fact::SolidTab,
        Fact::BaselineSet,
        Fact::InstructionsReady,
    ] {
        assert!(ready.has(fact), "{fact:?}");
    }
    assert!(!ready.has(Fact::LibraryIsRemote));
    assert!(!ready.has(Fact::CleanPicture));
    assert_eq!(ready.running(), [] as [LongJob; 0]);
    for group in GuideGroup::ALL {
        assert!(ready.has(Fact::Allows(group)), "{group:?}");
    }
}

#[test]
fn without_guide_locks_lifts_every_lock_and_keeps_the_other_facts() {
    let locked = CommandState::ready()
        .with(Fact::Allows(GuideGroup::FileOps), false)
        .with(Fact::Design, true);
    assert!(!locked.has(Fact::Allows(GuideGroup::FileOps)));
    let open = locked.without_guide_locks();
    for group in GuideGroup::ALL {
        assert!(open.has(Fact::Allows(group)), "{group:?}");
    }
    assert!(open.has(Fact::Design));
}
