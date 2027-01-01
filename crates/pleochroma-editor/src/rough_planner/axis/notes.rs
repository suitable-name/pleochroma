//! The answers to the buttons of the stone rows, one note per stone.

use std::collections::BTreeMap;

/// A stone of the shown results: its result and its place in it, numbered as `stone_choice` and
/// `LayoutEdits` number them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct StoneKey {
    /// The result's place in the shown results.
    pub result: u32,
    /// The stone's place in the result.
    pub stone: u32,
}

/// The answer to a button of one stone row. Level: 0 neutral, 1 good, 2 weak, 3 error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoneNote {
    /// The sentence shown in the row.
    pub text: String,
    /// The level of the sentence.
    pub level: i32,
    /// Whether the stone is still being worked on.
    pub working: bool,
}

/// The notes of the stones of the shown results.
#[derive(Default)]
pub struct StoneNotes(BTreeMap<StoneKey, StoneNote>);

impl StoneNotes {
    /// The stone `key` is being worked on; `text` says what happens. Replaces an older note.
    pub fn start(&mut self, key: StoneKey, text: impl Into<String>) {
        self.0.insert(
            key,
            StoneNote {
                text: text.into(),
                level: 0,
                working: true,
            },
        );
    }

    /// The note of `key` is now `text` at `level`; the work on the stone is over.
    pub fn tell(&mut self, key: StoneKey, text: impl Into<String>, level: i32) {
        self.0.insert(
            key,
            StoneNote {
                text: text.into(),
                level,
                working: false,
            },
        );
    }

    /// Takes the note of `key` away.
    pub fn clear(&mut self, key: StoneKey) {
        self.0.remove(&key);
    }

    /// Takes every note away.
    pub fn clear_all(&mut self) {
        self.0.clear();
    }

    /// The note of `key`, if it has one.
    #[must_use]
    pub fn of(&self, key: StoneKey) -> Option<&StoneNote> {
        self.0.get(&key)
    }

    /// Whether the stone `key` is still being worked on.
    #[must_use]
    pub fn is_working(&self, key: StoneKey) -> bool {
        self.of(key).is_some_and(|note| note.working)
    }

    /// Drops every note that says how something ended (a level above 0). Notes of running work
    /// and neutral ones stay.
    pub fn forget_outcomes(&mut self) {
        self.0.retain(|_, note| note.level == 0);
    }

    /// The notes that say how something ended at another stone than `key`. The landing of a
    /// re-fit takes them aside and gives them back with [`StoneNotes::give_back`]: it is the
    /// answer to an earlier press and no new edit, so it takes no other stone's answer away.
    #[must_use]
    pub fn outcomes_beside(&self, key: StoneKey) -> Vec<(StoneKey, StoneNote)> {
        self.0
            .iter()
            .filter(|&(other, note)| *other != key && note.level != 0)
            .map(|(other, note)| (*other, note.clone()))
            .collect()
    }

    /// Puts `notes` back at their stones.
    pub fn give_back(&mut self, notes: Vec<(StoneKey, StoneNote)>) {
        self.0.extend(notes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notes_of_stones_are_kept_apart() {
        let key = |stone| StoneKey { result: 0, stone };
        let note = |text: &str, level, working| StoneNote {
            text: text.to_string(),
            level,
            working,
        };
        let mut notes = StoneNotes::default();
        notes.start(key(0), "a");
        notes.start(key(1), "b");
        notes.tell(key(0), "done", 1);
        notes.tell(key(2), "turn", 0);
        assert_eq!(notes.of(key(0)), Some(&note("done", 1, false)));
        assert!(notes.is_working(key(1)));

        notes.forget_outcomes();
        assert_eq!(notes.of(key(0)), None);
        assert_eq!(notes.of(key(1)), Some(&note("b", 0, true)));
        assert_eq!(notes.of(key(2)), Some(&note("turn", 0, false)));

        notes.clear(key(1));
        assert!((0..3).all(|stone| !notes.is_working(key(stone))));
    }

    /// Fails when the landing of one re-fit takes away how the re-fit of another stone ended.
    #[test]
    fn the_outcomes_of_other_stones_come_back() {
        let key = |stone| StoneKey { result: 0, stone };
        let mut notes = StoneNotes::default();
        notes.tell(key(0), "fitted", 1);
        notes.tell(key(1), "no room", 3);
        notes.start(key(2), "fitting");
        notes.tell(key(3), "old", 1);

        let kept = notes.outcomes_beside(key(3));
        notes.forget_outcomes();
        assert_eq!(notes.of(key(0)), None);
        notes.give_back(kept);
        let text = |stone| notes.of(key(stone)).map(|note| note.text.as_str());
        assert_eq!(
            [0, 1, 2, 3].map(text),
            [Some("fitted"), Some("no room"), Some("fitting"), None]
        );
        assert!(notes.is_working(key(2)));
    }

    #[test]
    fn each_stone_keeps_its_own_note() {
        const FITTING: &str = "Fitting the piece again...";
        let key = |result, stone| StoneKey { result, stone };
        let (a, b, c) = (key(0, 0), key(0, 1), key(1, 0));
        let note = |text: &str, level, working| StoneNote {
            text: text.to_string(),
            level,
            working,
        };
        let mut notes = StoneNotes::default();
        assert_eq!(notes.of(a), None);
        assert!(!notes.is_working(a));

        notes.start(a, FITTING);
        notes.start(b, FITTING);
        assert!(notes.is_working(a) && notes.is_working(b));
        assert_eq!(notes.of(a), Some(&note(FITTING, 0, true)));
        assert_eq!(notes.of(b), Some(&note(FITTING, 0, true)));

        notes.tell(a, "The piece was fitted again.", 1);
        assert_eq!(
            notes.of(a),
            Some(&note("The piece was fitted again.", 1, false))
        );
        assert!(notes.is_working(b));

        notes.tell(c, "Drag the stone ...", 0);
        notes.forget_outcomes();
        assert_eq!(notes.of(a), None);
        assert!(notes.is_working(b));
        assert_eq!(notes.of(c), Some(&note("Drag the stone ...", 0, false)));

        notes.start(a, FITTING);
        notes.tell(a, "x", 3);
        notes.start(a, "y");
        assert_eq!(notes.of(a), Some(&note("y", 0, true)));

        notes.clear(b);
        assert_eq!(notes.of(b), None);
        assert!(notes.of(a).is_some());
        notes.clear_all();
        assert_eq!((notes.of(a), notes.of(b), notes.of(c)), (None, None, None));
    }
}
