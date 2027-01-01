//! The stored plan the layouts belong to, and what a rename, a delete or a save does to it.

use super::{
    atomic::PlanRow, format::differ_only_in_name, save::CommittedSave, stone_choices::StoneChoices,
};
use crate::gui::{
    rough_plan::{
        run::{ResultsRevision, ResultsSource},
        session::Session,
    },
    vault_write::VaultIdentity,
};
use pleochroma_cut_core::rough_plan::RoughModel;
use std::sync::Arc;

impl PlanRow {
    /// Whether `other` is this plan, under this name or another one.
    ///
    /// After a rename it parses both texts, up to 16 MB each: never call it with the library
    /// locked or on the window thread.
    pub(super) fn is_same_plan(&self, other: &Self) -> bool {
        self.id == other.id
            && self.created == other.created
            && self.version == other.version
            && differ_only_in_name(&self.payload, &other.payload)
    }
}

/// The stored plan the layouts in the session belong to: what a save compares with the
/// library before it writes.
///
/// While it is there, every layout of the list on screen is in the stored plan, in the same
/// place; edits since are not.
#[derive(Clone)]
pub(super) struct SourceBinding {
    /// The row as the open read it or the last save wrote it. Its name may be an older one.
    pub(super) row: Arc<PlanRow>,
    /// The name the plan has now.
    pub(super) name: String,
    /// The library the row is in.
    pub(super) vault: Arc<VaultIdentity>,
    /// The planner's stone choices the library holds for it.
    pub(super) choices: StoneChoices,
    /// The rough its color was fitted for.
    pub(super) model: RoughModel,
}

/// A write that ended, with what the window looked like when Save was pressed.
pub(super) struct SaveLanding {
    /// The list and its edits when Save was pressed.
    pub(super) revision: ResultsRevision,
    /// Every layout of it was written.
    pub(super) complete: bool,
    /// The window's stone choices at that moment.
    pub(super) asked: StoneChoices,
    /// What was stored.
    pub(super) committed: CommittedSave,
}

/// What the window has to show after a write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Landed {
    /// A complete save of a list that is still there.
    Bound,
    /// The binding to a stored plan went.
    SourceLost,
    /// Everything else.
    Unchanged,
}

/// The window's stone choices after a save: a stone the cutter has not touched since Save
/// (`now` equals `asked`) takes the stored choice (none: it is removed), a stone changed since
/// keeps `now`.
fn adopt_choices(now: &StoneChoices, asked: &StoneChoices, stored: &StoneChoices) -> StoneChoices {
    let mut adopted = StoneChoices::new();
    for key in now.keys().chain(asked.keys()).chain(stored.keys()) {
        let current = now.get(key);
        let choice = if current == asked.get(key) {
            stored.get(key)
        } else {
            current
        };
        if let Some(choice) = choice {
            adopted.insert(*key, choice.clone());
        }
    }
    adopted
}

impl Session {
    /// Binds what a finished write stored to the list it was taken from.
    pub(super) fn save_landed(&mut self, landing: SaveLanding) -> Landed {
        let SaveLanding {
            revision,
            complete,
            asked,
            committed,
        } = landing;
        let CommittedSave {
            revision: written,
            choices,
            vault,
            ..
        } = committed;
        let row = written.plan;
        let over_source = self
            .saved
            .source
            .as_ref()
            .is_some_and(|source| source.row.id == row.id);
        let Some(list) = self.run.list_of(revision) else {
            return self.source_overwritten(over_source);
        };
        if !complete {
            return self.source_overwritten(over_source);
        }
        let unedited = list.revision == revision;
        // A list without its rough cannot be saved, so there is none to bind.
        let Some(model) = list.shown.plan_model.clone() else {
            return Landed::Unchanged;
        };
        if matches!(
            list.shown.source,
            ResultsSource::Loaded { .. } | ResultsSource::Detached
        ) {
            list.shown.source = ResultsSource::Loaded {
                plan_id: row.id,
                name: row.name.clone(),
                created_at: row.created,
            };
            if let Some(loaded) = &mut self.saved.loaded {
                loaded.plan_id = row.id;
            }
        }
        let adopted = adopt_choices(&self.history.overrides.stones, &asked, &choices);
        self.saved.source = Some(SourceBinding {
            name: row.name.clone(),
            row: Arc::new(row),
            vault,
            choices,
            model,
        });
        self.history
            .edit_overrides(|rules| rules.stones = adopted);
        self.after_history();
        if unedited && let Some(list) = self.run.list_of(revision) {
            let present = list.revision;
            list.checkpoint(present);
        }
        Landed::Bound
    }

    /// A write replaced the stored plan of the binding with other layouts when `overwritten`:
    /// the layouts in the session are unsaved layouts without a stored plan then.
    fn source_overwritten(&mut self, overwritten: bool) -> Landed {
        if !overwritten {
            return Landed::Unchanged;
        }
        self.saved.source = None;
        self.run.detach_from_plan();
        Landed::SourceLost
    }

    /// The stored plan `id` is called `name` now. Returns whether it is the plan the layouts
    /// belong to; its name then changes wherever the session keeps it.
    pub(super) fn plan_renamed(&mut self, id: i64, name: &str) -> bool {
        let Some(source) = self.saved.source.as_mut().filter(|source| source.row.id == id) else {
            return false;
        };
        name.clone_into(&mut source.name);
        self.run.rename_plan(id, name);
        true
    }

    /// The stored plan `id` is gone. An open of it that is under way is given up. Returns
    /// whether the layouts belonged to it; they are unsaved layouts then.
    pub(super) fn plan_deleted(&mut self, id: i64) -> bool {
        if self.saved.opening == Some(id) {
            self.retire_open();
        }
        if self.saved.source.as_ref().is_none_or(|source| source.row.id != id) {
            return false;
        }
        self.saved.source = None;
        self.run.detach_from_plan();
        true
    }
}

#[cfg(test)]
impl SourceBinding {
    /// A binding to plan `id` of the test library `vault`, as if `model` had been stored in it.
    pub(super) fn for_test(
        vault: &super::tests_db::TestVault,
        id: i64,
        name: &str,
        model: RoughModel,
    ) -> Self {
        let identity = {
            let database = vault.lock().expect("lock");
            crate::gui::vault_write::VaultWriter::bind(&database)
                .expect("writer")
                .identity()
        };
        Self {
            row: Arc::new(PlanRow {
                id,
                name: name.to_owned(),
                created: 1_790_726_400,
                version: 1,
                payload: String::new(),
            }),
            name: name.to_owned(),
            vault: identity,
            choices: StoneChoices::new(),
            model,
        }
    }
}

#[cfg(test)]
impl super::SavedState {
    /// Makes [`SourceBinding::for_test`] the binding, for the tests outside this folder.
    pub(in crate::gui::rough_plan) fn bind_for_test(
        &mut self,
        vault: &super::tests_db::TestVault,
        id: i64,
        name: &str,
        model: RoughModel,
    ) {
        self.source = Some(SourceBinding::for_test(vault, id, name, model));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::rough_plan::{
            colour_link::shown_plan,
            run::{RunState, Screen},
            saved::{
                LoadedFingerprints,
                fixtures::{plain_block, sample_layout},
                tests_db::{TestVault, library},
            },
        },
        local_time::{WallClock, with_test_offset},
    };
    use pleochroma_cut_core::rough_plan::orientation::StoneChoice;
    use pleochroma_editor::rough_planner::saved_texts::banner_text;
    use std::collections::BTreeMap;

    const CREATED: i64 = 1_790_726_400;

    fn loaded() -> ResultsSource {
        ResultsSource::Loaded {
            plan_id: 4,
            name: "Old".to_owned(),
            created_at: CREATED,
        }
    }

    /// One layout of the plain block, bound to plan 4 of `vault`.
    fn bound(vault: &TestVault, source: ResultsSource) -> Session {
        let mut session = Session::default();
        session.run.shown.layouts = vec![sample_layout()];
        session.run.shown.plan_model = Some(plain_block());
        session.history.model = plain_block();
        session.run.shown.source = source;
        session.saved.source = Some(SourceBinding::for_test(vault, 4, "Old", plain_block()));
        session
    }

    /// The three places a saved plan can be on screen, each on the heap.
    struct ThreeSessions {
        opened: Box<Session>,
        planned: Box<Session>,
        aside: Box<Session>,
    }

    /// An opened plan, planned layouts that were saved, and an opened plan a run set aside.
    fn three_sessions(vault: &TestVault) -> ThreeSessions {
        let mut opened = bound(vault, loaded());
        opened.run.publish_revision(true, 1);
        opened.saved.loaded = Some(LoadedFingerprints {
            plan_id: 4,
            library_id: None,
            shapes: BTreeMap::new(),
        });
        let mut planned = bound(vault, ResultsSource::Planned);
        planned.run.publish_revision(false, 1);
        let revision = planned.run.revision;
        assert!(planned.run.checkpoint(revision));
        let mut aside = bound(vault, loaded());
        aside.run.publish_revision(true, 1);
        aside.begin_result_run(Screen::default());
        ThreeSessions {
            opened: Box::new(opened),
            planned: Box::new(planned),
            aside: Box::new(aside),
        }
    }

    #[test]
    fn a_rename_reaches_every_place_that_names_the_plan_on_screen() {
        let vault = library();
        let ThreeSessions {
            mut opened,
            mut planned,
            mut aside,
        } = three_sessions(&vault);
        for session in [&mut opened, &mut planned, &mut aside] {
            assert!(!session.plan_renamed(5, "Other"));
            assert_eq!(session.saved.source_plan(), Some((4, "Old")));
        }
        assert_eq!(opened.run.shown.source, loaded(), "another plan was renamed");
        for session in [&mut opened, &mut planned, &mut aside] {
            assert!(session.plan_renamed(4, "New"));
            assert_eq!(session.saved.source_plan(), Some((4, "New")));
        }
        assert!(aside.run.restore_replaced().is_some());
        let banner = banner_text("New", WallClock::at(CREATED).seconds());
        assert_eq!(shown_plan(&opened), Some((4, "New".to_owned())));
        assert_eq!(shown_plan(&planned), Some((4, "New".to_owned())));
        assert_eq!(opened.run.banner(), banner);
        assert_eq!(planned.run.banner(), "");
        assert_eq!(aside.run.banner(), banner);

        let mut unbound = bound(&vault, loaded());
        unbound.saved.source = None;
        assert!(!unbound.plan_renamed(4, "New"));
        assert_eq!(unbound.run.shown.source, loaded());
    }

    #[test]
    fn the_banner_shows_the_local_date_of_the_plan() {
        let mut run = RunState::default();
        run.shown.source = loaded();
        let east = with_test_offset(43_200, || run.banner());
        let west = with_test_offset(-43_200, || run.banner());
        assert_eq!(
            east,
            "Saved plan \"Old\" \u{b7} 2026-09-30 \u{b7} Re-Plan uses the current model and settings"
        );
        assert_eq!(
            west,
            "Saved plan \"Old\" \u{b7} 2026-09-29 \u{b7} Re-Plan uses the current model and settings"
        );
    }

    fn assert_detached(session: &Session, source: &ResultsSource) {
        assert!(session.run.results_unsaved);
        assert!(session.saved.source.is_none());
        assert_eq!(shown_plan(session), None);
        assert_eq!(session.run.banner(), "");
        assert_eq!(session.run.shown.source, *source);
    }

    #[test]
    fn deleting_the_plan_on_screen_makes_its_layouts_unsaved() {
        let vault = library();
        let ThreeSessions {
            mut opened,
            mut planned,
            mut aside,
        } = three_sessions(&vault);
        for session in [&mut opened, &mut planned] {
            assert!(!session.plan_deleted(5));
            assert!(!session.run.results_unsaved);
            assert_eq!(shown_plan(session), Some((4, "Old".to_owned())));
            assert!(session.plan_deleted(4));
        }
        assert_detached(&opened, &ResultsSource::Detached);
        assert_detached(&planned, &ResultsSource::Planned);
        assert_eq!(opened.saved.loaded_plan_id(), Some(4), "the foreign ids stay");

        assert!(aside.plan_deleted(4));
        assert!(aside.run.restore_replaced().is_some());
        assert_detached(&aside, &ResultsSource::Detached);
    }

    fn written(vault: &TestVault) -> CommittedSave {
        CommittedSave::for_test(vault, 4, "Aqua", CREATED, StoneChoices::new())
    }

    /// A complete write of the layouts at `revision`, nothing edited meanwhile.
    fn land(session: &mut Session, vault: &TestVault, revision: ResultsRevision) -> Landed {
        session.save_landed(SaveLanding {
            revision,
            complete: true,
            asked: StoneChoices::new(),
            committed: written(vault),
        })
    }

    /// Publishes another list and returns its revision.
    fn publish(session: &mut Session) -> ResultsRevision {
        session.run.generation += 1;
        session.run.publish_revision(false, 1);
        session.run.revision
    }

    #[test]
    fn a_save_of_unchanged_layouts_sets_the_checkpoint() {
        let vault = library();
        let other = ResultsSource::Loaded {
            plan_id: 3,
            name: "Old".to_owned(),
            created_at: CREATED - 1,
        };
        for before in [ResultsSource::Planned, other, ResultsSource::Detached] {
            let mut session = bound(&vault, before.clone());
            if before != ResultsSource::Planned {
                session.saved.loaded = Some(LoadedFingerprints {
                    plan_id: 3,
                    library_id: None,
                    shapes: BTreeMap::new(),
                });
            }
            let revision = publish(&mut session);
            assert_eq!(land(&mut session, &vault, revision), Landed::Bound);
            assert!(!session.run.results_unsaved, "{before:?}");
            assert_eq!(session.saved.source_plan(), Some((4, "Aqua")));
            if before == ResultsSource::Planned {
                assert_eq!(session.run.shown.source, ResultsSource::Planned);
            } else {
                let after = ResultsSource::Loaded {
                    plan_id: 4,
                    name: "Aqua".to_owned(),
                    created_at: CREATED,
                };
                assert_eq!(session.run.shown.source, after);
                assert_eq!(session.saved.loaded_plan_id(), Some(4));
            }
        }
    }

    #[test]
    fn a_save_that_ends_while_a_plan_runs_marks_the_set_aside_layouts_saved() {
        let vault = library();

        let mut aside = bound(&vault, loaded());
        let revision = publish(&mut aside);
        aside.begin_result_run(Screen::default());
        assert_eq!(land(&mut aside, &vault, revision), Landed::Bound);
        assert!(aside.run.restore_replaced().is_some());
        assert!(!aside.run.results_unsaved);
        let banner = banner_text("Aqua", WallClock::at(CREATED).seconds());
        assert_eq!(aside.run.banner(), banner);

        let mut gone = bound(&vault, ResultsSource::Planned);
        gone.saved.source = None;
        let revision = publish(&mut gone);
        publish(&mut gone);
        assert_eq!(land(&mut gone, &vault, revision), Landed::Unchanged);
        assert!(gone.run.results_unsaved);
        assert_eq!(gone.saved.source_plan(), None);

        let mut overwritten = bound(&vault, ResultsSource::Planned);
        let revision = publish(&mut overwritten);
        publish(&mut overwritten);
        assert_eq!(land(&mut overwritten, &vault, revision), Landed::SourceLost);
        assert_eq!(overwritten.saved.source_plan(), None);
        assert!(overwritten.run.results_unsaved);
    }

    /// The pose of one stone on screen, as asked for, as stored and as adopted.
    struct ChoiceRow {
        now: Option<u8>,
        asked: Option<u8>,
        stored: Option<u8>,
        adopted: Option<u8>,
    }

    impl ChoiceRow {
        const fn new(
            now: Option<u8>,
            asked: Option<u8>,
            stored: Option<u8>,
            adopted: Option<u8>,
        ) -> Self {
            Self {
                now,
                asked,
                stored,
                adopted,
            }
        }
    }

    #[test]
    fn choices_changed_since_the_save_win_over_the_stored_ones() {
        let choice = |pose| StoneChoice {
            pose,
            ..StoneChoice::default()
        };
        let rows = [
            ChoiceRow::new(Some(1), Some(1), Some(2), Some(2)),
            ChoiceRow::new(Some(1), Some(1), None, None),
            ChoiceRow::new(Some(3), Some(1), Some(2), Some(3)),
            ChoiceRow::new(Some(1), None, None, Some(1)),
            ChoiceRow::new(None, None, Some(2), Some(2)),
            ChoiceRow::new(None, Some(1), Some(1), None),
        ];
        let column = |pick: fn(&ChoiceRow) -> Option<u8>| {
            rows.iter()
                .zip(0_u32..)
                .filter_map(|(row, stone)| Some(((0, stone), choice(pick(row)?))))
                .collect::<StoneChoices>()
        };
        let now = column(|row| row.now);
        let asked = column(|row| row.asked);
        let stored = column(|row| row.stored);
        assert_eq!(adopt_choices(&now, &asked, &stored), column(|row| row.adopted));
        assert_eq!(adopt_choices(&asked, &asked, &stored), stored);
    }

    #[test]
    fn an_open_of_the_deleted_plan_is_given_up() {
        let mut session = Session::default();
        session.saved.opening = Some(4);
        let seq = session.saved.open_seq;
        assert!(!session.plan_deleted(5));
        assert_eq!(session.saved.open_seq, seq);
        assert!(!session.plan_deleted(4));
        assert_eq!(session.saved.open_seq, seq + 1);
        session.saved.opening = None;
        assert!(!session.plan_deleted(4));
        assert_eq!(session.saved.open_seq, seq + 1);

        let mut empty = RunState::default();
        empty.detach_from_plan();
        assert!(!empty.results_unsaved, "no layouts, nothing to lose");
    }
}
