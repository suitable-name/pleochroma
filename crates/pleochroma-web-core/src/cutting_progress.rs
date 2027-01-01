//! Cutting Mode's marks in browser storage.
//!
//! A legacy fingerprint only counts once its replacement has been saved under the primary
//! key and can be read back there. Every write first reads the record again and writes
//! nothing when it is not the one last seen, so another tab's newer marks are not replaced
//! by older ones. Browser storage has no compare-and-set: a write of another tab that lands
//! between that read and the write still goes unnoticed.

use crate::storage_keys::{MarkKeys, UNREADABLE_TEXT_KEY};
use pleochroma_editor::cutting_mode::{
    CuttingStep,
    progress::{MarkChange, Progress},
};
use std::collections::BTreeMap;

/// The contents of one browser marks record.
pub type Marks = BTreeMap<String, String>;

/// What storage holds under one key.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum Slot {
    /// Nothing is stored, or storage cannot be read at all.
    #[default]
    Absent,
    /// Something is stored that does not read as marks.
    Unreadable,
    /// The stored marks.
    Marks(Marks),
}

/// Browser storage for a single stone at a time.
pub trait MarkStore {
    /// Reads the record that a subsequent open would see.
    fn load(&mut self, stone: &str) -> Slot;

    /// Whether storage accepted the write. An empty set of marks is a record too.
    fn save(&mut self, stone: &str, marks: &Marks) -> bool;
}

/// What became of a change of the marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Commit {
    /// The change is stored and was read back.
    Saved,
    /// Storage did not take the change; it lasts in memory only.
    NotStored,
    /// The stored record was changed elsewhere. Nothing was written and the change was not
    /// made; the newer record is the one held now.
    Outdated,
    /// The stored record was changed elsewhere and does not read as marks. Nothing was written
    /// and the change was not made; opening the marks again starts new ones.
    Unreadable,
}

impl Commit {
    /// Whether the change was made, stored or not.
    #[must_use]
    pub const fn made(self) -> bool {
        matches!(self, Self::Saved | Self::NotStored)
    }
}

/// A failed write when opening a design or filing its marks under a new id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadIssue {
    /// The original marks are still in use. Reopening retries the upgrade.
    Upgrade,
    /// Marks held in memory could not be filed under a newly assigned id.
    Save,
}

/// The marks kept by Cutting Mode, both as stored and as read by the editor.
#[derive(Debug)]
pub struct CuttingProgress {
    marks: Marks,
    progress: Progress,
    issue: Option<LoadIssue>,
    /// The stored record as last read or written under the current keys.
    seen: Slot,
}

impl CuttingProgress {
    /// Loads the marks before choosing where to resume. A requested step takes precedence.
    #[must_use]
    pub fn open(
        keys: &MarkKeys,
        steps: &[CuttingStep],
        start: Option<usize>,
        store: &mut impl MarkStore,
    ) -> (Self, usize) {
        let mut loaded = Self {
            marks: Marks::new(),
            progress: Progress::default(),
            issue: None,
            seen: Slot::Absent,
        };
        loaded.rebind(keys, steps, store);
        let position = start
            .filter(|&wanted| wanted < steps.len())
            .unwrap_or_else(|| loaded.progress.resume_position(steps));
        (loaded, position)
    }

    /// The primary slot wins over the old text hash. Retain any in-memory marks if
    /// neither exists. An upgrade writes only the primary slot, never the fallback.
    pub fn rebind(&mut self, keys: &MarkKeys, steps: &[CuttingStep], store: &mut impl MarkStore) {
        self.issue = None;
        if keys.primary == UNREADABLE_TEXT_KEY {
            // This shared key does not identify a stone.
            self.issue = Some(LoadIssue::Save);
            self.seen = Slot::Absent;
            return;
        }
        let found = stored_slot(keys, store);
        let filing = !matches!(found, Slot::Marks(_)) && !self.marks.is_empty();
        if let Slot::Marks(marks) = &found {
            self.hold(marks.clone());
        }
        self.seen = found;
        let changes = self.progress.upgrade(steps);
        if changes.is_empty() && !filing {
            return;
        }
        let mut candidate = self.marks.clone();
        apply_changes(&mut candidate, &changes);
        let failed = if changes.is_empty() {
            LoadIssue::Save
        } else {
            LoadIssue::Upgrade
        };
        let now = stored_slot(keys, store);
        if now != self.seen {
            self.take_newer(now);
            self.issue = Some(failed);
        } else if save_confirmed(&keys.primary, &candidate, store) {
            self.progress.apply(&changes);
            self.seen = Slot::Marks(candidate.clone());
            self.marks = candidate;
        } else {
            self.issue = Some(failed);
        }
    }

    /// Shows `marks` as the current ones.
    fn hold(&mut self, marks: Marks) {
        self.progress = Progress::from_marks(marks.clone());
        self.marks = marks;
    }

    /// Takes over a record changed elsewhere. One that cannot be read leaves the marks held
    /// here, and stays different from the one seen, so that it is not written over.
    fn take_newer(&mut self, now: Slot) {
        match &now {
            Slot::Marks(marks) => self.hold(marks.clone()),
            Slot::Absent => {
                self.marks.clear();
                self.progress.clear();
            }
            Slot::Unreadable => return,
        }
        self.seen = now;
    }

    /// What to report after an open or a change of id.
    #[must_use]
    pub const fn issue(&self) -> Option<LoadIssue> {
        self.issue
    }

    /// The progress to show.
    #[must_use]
    pub const fn progress(&self) -> &Progress {
        &self.progress
    }

    /// Every stored entry, including marks for steps no longer in the plan.
    #[must_use]
    pub const fn marks(&self) -> &Marks {
        &self.marks
    }

    /// Makes a user's change and stores it.
    ///
    /// An edit stays in memory when storage does not take it. When the stored record was
    /// changed elsewhere the edit is not made at all, since it was chosen from older marks.
    pub fn commit(
        &mut self,
        keys: &MarkKeys,
        changes: &[MarkChange],
        store: &mut impl MarkStore,
    ) -> Commit {
        let filed = keys.primary != UNREADABLE_TEXT_KEY;
        if filed {
            let now = stored_slot(keys, store);
            if now != self.seen {
                let refused = if now == Slot::Unreadable {
                    Commit::Unreadable
                } else {
                    Commit::Outdated
                };
                self.take_newer(now);
                return refused;
            }
        }
        self.progress.apply(changes);
        apply_changes(&mut self.marks, changes);
        if filed && save_confirmed(&keys.primary, &self.marks, store) {
            self.seen = Slot::Marks(self.marks.clone());
            Commit::Saved
        } else {
            Commit::NotStored
        }
    }

    /// Clears all marks on an explicit reset.
    pub fn clear(&mut self) {
        self.marks.clear();
        self.progress.clear();
        self.issue = None;
        self.seen = Slot::Absent;
    }
}

/// What a reopen would find: the primary record, else the legacy one.
fn stored_slot(keys: &MarkKeys, store: &mut impl MarkStore) -> Slot {
    let primary = store.load(&keys.primary);
    if matches!(primary, Slot::Marks(_)) {
        return primary;
    }
    match keys.legacy.as_deref().map(|key| store.load(key)) {
        None | Some(Slot::Absent) => primary,
        Some(legacy) => legacy,
    }
}

/// Writes `marks` and reads them back. A session storage write can succeed while an older
/// local storage record still takes precedence on the next read.
fn save_confirmed(key: &str, marks: &Marks, store: &mut impl MarkStore) -> bool {
    store.save(key, marks) && matches!(store.load(key), Slot::Marks(read) if read == *marks)
}

fn apply_changes(marks: &mut Marks, changes: &[MarkChange]) {
    for change in changes {
        match change {
            MarkChange::Mark { key, signature } => {
                marks.insert(key.clone(), signature.clone());
            }
            MarkChange::Unmark { key } => {
                marks.remove(key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Commit, CuttingProgress, LoadIssue, MarkStore, Marks, Slot};
    use crate::storage_keys::{MarkKeys, StoredMarks, mark_keys, mark_keys_from_text};
    use pleochroma_cut_core::{
        ConstraintTier, Design, PreformSpec, ScheduleMeta, native::CompatColorMemo,
    };
    use pleochroma_editor::cutting_mode::{CuttingPlan, build_plan, progress::StepState};
    use std::collections::BTreeMap;

    // Independent FNV-1a fingerprints of the unsized 96-tooth standard round brilliant.
    const GIRDLE_V1: &str = "59a7e13aa625a269";
    const GIRDLE_V2: &str = "2:b601663cc8e2c174:1.000000:-";
    const MAIN_V1: &str = "fbcd088ee4edff64";
    const MAIN_V2: &str = "2:9b747d7b8a3adbd8:0.590000:-";
    const TABLE_V1: &str = "2442f7903c115d02";
    const TABLE_V2: &str = "2:a354eb12e4eb9915:0.320000:-";

    fn fixture() -> (MarkKeys, CuttingPlan) {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let id = "f9d36543-b92b-4317-a31d-3f225f7a43c2";
        let keys = mark_keys(id, &design, &CompatColorMemo::default());
        let solved = design.solve().expect("pinned round brilliant");
        let plan = build_plan(&design, &solved, &[]).expect("a cutting plan");
        (keys, plan)
    }

    fn mixed_marks() -> Marks {
        Marks::from([
            ("t4".to_owned(), GIRDLE_V1.to_owned()),
            ("t2#12".to_owned(), MAIN_V1.to_owned()),
            ("t0".to_owned(), TABLE_V1.to_owned()),
            ("t2#24".to_owned(), MAIN_V2.to_owned()),
            ("t5".to_owned(), TABLE_V1.to_owned()),
            ("t2#36".to_owned(), TABLE_V1.to_owned()),
            ("t99".to_owned(), MAIN_V1.to_owned()),
        ])
    }

    fn upgraded_marks() -> Marks {
        let mut expected = mixed_marks();
        expected.insert("t4".to_owned(), GIRDLE_V2.to_owned());
        expected.insert("t2#12".to_owned(), MAIN_V2.to_owned());
        expected.insert("t0".to_owned(), TABLE_V2.to_owned());
        expected
    }

    #[derive(Default, Clone, Copy)]
    enum Write {
        #[default]
        Save,
        Refuse,
        Shadowed,
    }

    #[derive(Default)]
    struct Storage {
        slots: BTreeMap<String, String>,
        writes: Vec<String>,
        behavior: Write,
        replace_after_read: Option<Marks>,
    }

    impl Storage {
        fn seed(&mut self, stone: &str, marks: Marks) {
            let json = serde_json::to_string(&StoredMarks::new(marks)).expect("encode marks");
            self.slots.insert(stone.to_owned(), json);
        }
    }

    impl Storage {
        fn marks(&mut self, stone: &str) -> Option<Marks> {
            match self.load(stone) {
                Slot::Marks(marks) => Some(marks),
                Slot::Absent | Slot::Unreadable => None,
            }
        }
    }

    impl MarkStore for Storage {
        fn load(&mut self, stone: &str) -> Slot {
            let Some(json) = self.slots.get(stone) else {
                return Slot::Absent;
            };
            let Ok(record) = serde_json::from_str::<StoredMarks>(json) else {
                return Slot::Unreadable;
            };
            if let Some(newer) = self.replace_after_read.take() {
                self.seed(stone, newer);
            }
            Slot::Marks(record.marks)
        }

        fn save(&mut self, stone: &str, marks: &Marks) -> bool {
            self.writes.push(stone.to_owned());
            match self.behavior {
                Write::Save => {
                    self.seed(stone, marks.clone());
                    true
                }
                Write::Refuse => false,
                Write::Shadowed => true,
            }
        }
    }

    #[test]
    fn opening_upgrades_before_resume_and_reopening_does_not_write_again() {
        let (keys, plan) = fixture();
        let steps = &plan.steps;
        let mut store = Storage::default();
        let legacy = keys.legacy.as_deref().expect("text hash");
        store.seed(legacy, mixed_marks());

        let (loaded, position) = CuttingProgress::open(&keys, steps, None, &mut store);
        assert_eq!(loaded.issue(), None);
        assert_eq!(position, 1, "resume after the completed girdle");
        assert_eq!(loaded.marks(), &upgraded_marks());
        assert_eq!(store.marks(&keys.primary), Some(upgraded_marks()));
        assert_eq!(store.marks(legacy), Some(mixed_marks()));
        assert_eq!(loaded.progress().state(&steps[1]), StepState::Changed);
        assert_eq!(loaded.progress().state(&steps[7]), StepState::Done);
        let main = &steps[5];
        assert_eq!(loaded.progress().state(main), StepState::NotDone);
        assert!(loaded.progress().chip_ticked(main, 1));
        assert!(loaded.progress().chip_ticked(main, 2));
        assert!(!loaded.progress().chip_ticked(main, 3));

        let (reopened, resumed) = CuttingProgress::open(&keys, steps, None, &mut store);
        assert_eq!(resumed, 1);
        assert_eq!(reopened.progress(), loaded.progress());
        assert_eq!(reopened.marks(), &upgraded_marks());
        assert_eq!(store.writes, [keys.primary.as_str()]);
    }

    #[test]
    fn rebind_upgrades_the_new_primary_without_overwriting_the_old_slot() {
        let (keys, plan) = fixture();
        let steps = &plan.steps;
        let mut store = Storage::default();
        let legacy = keys.legacy.as_ref().expect("text hash");
        let old_keys = MarkKeys {
            primary: legacy.clone(),
            legacy: None,
        };
        let original = Marks::from([("t0".to_owned(), TABLE_V2.to_owned())]);
        store.seed(legacy, original.clone());
        let (mut loaded, position) = CuttingProgress::open(&old_keys, steps, Some(5), &mut store);
        assert_eq!(position, 5);
        assert_eq!(store.writes, [] as [String; 0]);

        store.seed(&keys.primary, mixed_marks());
        loaded.rebind(&keys, steps, &mut store);
        assert_eq!(loaded.issue(), None);
        assert_eq!(loaded.marks(), &upgraded_marks());
        assert_eq!(loaded.progress().state(&steps[0]), StepState::Done);
        assert!(loaded.progress().chip_ticked(&steps[5], 1));
        assert_eq!(store.marks(&keys.primary), Some(upgraded_marks()));
        assert_eq!(store.marks(legacy), Some(original));
        loaded.rebind(&keys, steps, &mut store);
        assert_eq!(store.writes, [keys.primary.as_str()]);
    }

    #[test]
    fn refused_and_shadowed_writes_keep_v1_marks_until_retry_succeeds() {
        let (keys, plan) = fixture();
        let steps = &plan.steps;
        for behavior in [Write::Refuse, Write::Shadowed] {
            let mut store = Storage {
                behavior,
                ..Storage::default()
            };
            store.seed(&keys.primary, mixed_marks());
            let (mut loaded, position) = CuttingProgress::open(&keys, steps, None, &mut store);
            assert_eq!(position, 0);
            assert_eq!(loaded.issue(), Some(LoadIssue::Upgrade));
            assert_eq!(loaded.progress().state(&steps[0]), StepState::Changed);
            assert!(!loaded.progress().chip_ticked(&steps[5], 1));
            assert!(loaded.progress().chip_ticked(&steps[5], 2));
            assert_eq!(loaded.marks(), &mixed_marks());
            assert_eq!(store.marks(&keys.primary), Some(mixed_marks()));

            store.behavior = Write::Save;
            loaded.rebind(&keys, steps, &mut store);
            assert_eq!(loaded.issue(), None);
            assert_eq!(loaded.progress().state(&steps[0]), StepState::Done);
            assert!(loaded.progress().chip_ticked(&steps[5], 1));
            let (reopened, resumed) = CuttingProgress::open(&keys, steps, None, &mut store);
            assert_eq!(resumed, 1);
            assert_eq!(reopened.marks(), &upgraded_marks());
            assert_eq!(store.writes.len(), 2);
        }
    }

    #[test]
    fn an_unreadable_design_keeps_marks_in_memory_until_given_a_real_key() {
        let (keys, plan) = fixture();
        let unreadable = mark_keys_from_text("", None);
        let mut store = Storage::default();
        store.seed(&unreadable.primary, mixed_marks());
        let (mut loaded, _) = CuttingProgress::open(&unreadable, &plan.steps, None, &mut store);
        assert!(loaded.marks().is_empty());
        let changes = loaded.progress().mark_done(&plan.steps[7]);
        assert_eq!(
            loaded.commit(&unreadable, &changes, &mut store),
            Commit::NotStored
        );
        assert_eq!(loaded.progress().state(&plan.steps[7]), StepState::Done);
        assert_eq!(store.writes, [] as [String; 0]);

        loaded.rebind(&keys, &plan.steps, &mut store);
        assert_eq!(loaded.issue(), None);
        assert_eq!(store.writes, [keys.primary.as_str()]);
        assert_eq!(store.marks(&unreadable.primary), Some(mixed_marks()));
        let table = Marks::from([("t0".to_owned(), TABLE_V2.to_owned())]);
        assert_eq!(store.marks(&keys.primary), Some(table));
    }

    #[test]
    fn a_newer_record_seen_before_the_upgrade_is_never_overwritten() {
        let (keys, plan) = fixture();
        let newer = Marks::from([("t0".to_owned(), TABLE_V2.to_owned())]);
        let mut store = Storage {
            replace_after_read: Some(newer.clone()),
            ..Storage::default()
        };
        store.seed(&keys.primary, mixed_marks());
        let (loaded, _) = CuttingProgress::open(&keys, &plan.steps, None, &mut store);
        assert_eq!(loaded.issue(), Some(LoadIssue::Upgrade));
        assert_eq!(store.marks(&keys.primary), Some(newer));
        assert_eq!(store.writes, [] as [String; 0]);
    }

    #[test]
    fn the_edit_after_a_stale_read_keeps_the_newer_record() {
        let (keys, plan) = fixture();
        // The other tab took the girdle's mark back and ticked a chip.
        let newer = Marks::from([("t2#24".to_owned(), MAIN_V2.to_owned())]);
        let mut store = Storage {
            replace_after_read: Some(newer.clone()),
            ..Storage::default()
        };
        store.seed(&keys.primary, mixed_marks());
        let (mut loaded, _) = CuttingProgress::open(&keys, &plan.steps, None, &mut store);
        assert_eq!(loaded.marks(), &newer);

        let changes = loaded.progress().mark_done(&plan.steps[7]);
        assert_eq!(loaded.commit(&keys, &changes, &mut store), Commit::Saved);
        let mut expected = newer;
        expected.insert("t0".to_owned(), TABLE_V2.to_owned());
        assert_eq!(store.marks(&keys.primary), Some(expected.clone()));
        assert_eq!(store.writes, [keys.primary.as_str()]);
        let (reopened, _) = CuttingProgress::open(&keys, &plan.steps, None, &mut store);
        assert_eq!(reopened.marks(), &expected);
    }

    #[test]
    fn an_edit_of_outdated_marks_is_refused_and_can_be_repeated() {
        let (keys, plan) = fixture();
        let table = &plan.steps[7];
        let mut store = Storage::default();
        let (mut loaded, _) = CuttingProgress::open(&keys, &plan.steps, None, &mut store);
        let newer = Marks::from([("t0".to_owned(), TABLE_V2.to_owned())]);
        store.seed(&keys.primary, newer.clone());

        // Chosen while the step looked undone: applied to the newer marks it would undo it.
        let changes = loaded.progress().toggle_done(table);
        assert_eq!(loaded.commit(&keys, &changes, &mut store), Commit::Outdated);
        assert_eq!(store.writes, [] as [String; 0]);
        assert_eq!(store.marks(&keys.primary), Some(newer));
        assert_eq!(loaded.progress().state(table), StepState::Done);

        let changes = loaded.progress().toggle_done(table);
        assert_eq!(loaded.commit(&keys, &changes, &mut store), Commit::Saved);
        assert_eq!(store.marks(&keys.primary), Some(Marks::new()));
        assert_eq!(store.writes, [keys.primary.as_str()]);
    }

    #[test]
    fn a_removal_elsewhere_and_an_unreadable_record_are_not_written_over() {
        let (keys, plan) = fixture();
        let table = &plan.steps[7];
        for garbled in [false, true] {
            let mut store = Storage::default();
            store.seed(&keys.primary, mixed_marks());
            let (mut loaded, _) = CuttingProgress::open(&keys, &plan.steps, None, &mut store);
            store.writes.clear();
            if garbled {
                store
                    .slots
                    .insert(keys.primary.clone(), "not marks".to_owned());
            } else {
                store.slots.remove(&keys.primary);
            }
            let held = loaded.marks().clone();
            // An unreadable record stays refused; a removal is taken over at once.
            let (attempts, answer) = if garbled {
                (2, Commit::Unreadable)
            } else {
                (1, Commit::Outdated)
            };
            for _ in 0..attempts {
                let changes = loaded.progress().toggle_done(table);
                assert_eq!(loaded.commit(&keys, &changes, &mut store), answer);
            }
            assert_eq!(store.writes, [] as [String; 0]);
            let expected = if garbled { held } else { Marks::new() };
            assert_eq!(loaded.marks(), &expected);
        }
    }

    #[test]
    fn a_write_that_does_not_read_back_is_not_reported_as_saved() {
        let (keys, plan) = fixture();
        for behavior in [Write::Refuse, Write::Shadowed] {
            let mut store = Storage::default();
            let (mut loaded, _) = CuttingProgress::open(&keys, &plan.steps, None, &mut store);
            store.behavior = behavior;
            let changes = loaded.progress().mark_done(&plan.steps[7]);
            assert_eq!(
                loaded.commit(&keys, &changes, &mut store),
                Commit::NotStored
            );
            assert_eq!(loaded.progress().state(&plan.steps[7]), StepState::Done);
            // The retry stores the edit held in memory with the next one.
            store.behavior = Write::Save;
            let changes = loaded.progress().mark_done(&plan.steps[0]);
            assert_eq!(loaded.commit(&keys, &changes, &mut store), Commit::Saved);
            assert_eq!(store.marks(&keys.primary).as_ref(), Some(loaded.marks()));
        }
    }
}
