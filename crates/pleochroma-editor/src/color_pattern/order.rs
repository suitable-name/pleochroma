//! The order of the layer list, the identity of each layer and the layers the cutter hid, as
//! pure rules.
//!
//! A pattern stores its zones bottom to top: the base first (index 0), later zones cover earlier
//! ones. The window lists them the way image editors do, the top layer first and the base last, so
//! a list row (a view index) and a stored index are mirror images of each other. Every layer has
//! a number of its own for the life of the session ([`LayerId`], kept by stored index in
//! [`LayerIds`]), so a mark or a selection stays with its layer. [`Remap`] says what an edit did
//! to the list. Hiding a layer (the eye) only lasts for the open session: [`Hidden`] holds the
//! numbers.

/// The mirror of `index` in a pattern of `zones` zones besides the base.
///
/// A stored index becomes the list row that shows it, and a list row becomes the stored index
/// it shows. An index past the last one maps to 0.
#[must_use]
pub const fn flip(index: usize, zones: usize) -> usize {
    zones.saturating_sub(index)
}

/// The stored index of list row `row` (`ColorPatternModel.zone_rows` order), or `None` for a row
/// the list does not have.
#[must_use]
pub fn row_to_stored(row: i32, zones: usize) -> Option<usize> {
    let row = usize::try_from(row).ok().filter(|row| *row <= zones)?;
    Some(flip(row, zones))
}

/// The list row of stored zone `stored` (the base is the last row).
#[must_use]
pub const fn stored_to_row(stored: usize, zones: usize) -> usize {
    flip(stored, zones)
}

/// What an edit did to the layer list, so the numbers of the layers stay with their layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Remap {
    /// The zones keep their indices (a parameter, a color, a name).
    Keep,
    /// The zones are not the same ones any more (a template, a preset).
    Clear,
    /// A zone was inserted at this stored index; the ones from there up move up by one.
    Insert(usize),
    /// The zone at this stored index was removed; the ones above it move down by one.
    Remove(usize),
    /// The zone at `from` was taken out and put back at `to`.
    Move {
        /// The stored index the zone had.
        from: usize,
        /// The stored index it has now.
        to: usize,
    },
}

/// The identity of one layer for the life of a session. The base is [`Self::BASE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LayerId(i32);

impl LayerId {
    /// The base layer.
    pub const BASE: Self = Self(0);

    /// The layer's number.
    #[must_use]
    pub const fn number(self) -> i32 {
        self.0
    }

    /// The identity with this number; it may belong to no layer.
    #[must_use]
    pub const fn from_number(number: i32) -> Self {
        Self(number)
    }

    /// The next new layer's identity; `next` counts up and is never reset.
    const fn fresh(next: &mut i32) -> Self {
        let id = Self(*next);
        *next = next.saturating_add(1);
        id
    }
}

/// The identities of a pattern's layers by stored index, without the base.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayerIds(Vec<LayerId>);

impl LayerIds {
    /// The identity of the layer at stored index `stored` (0 is the base).
    #[must_use]
    pub fn id_at(&self, stored: usize) -> Option<LayerId> {
        stored
            .checked_sub(1)
            .map_or(Some(LayerId::BASE), |at| self.0.get(at).copied())
    }

    /// The stored index of the layer `id`.
    #[must_use]
    pub fn index_of(&self, id: LayerId) -> Option<usize> {
        if id == LayerId::BASE {
            return Some(0);
        }
        self.0
            .iter()
            .position(|held| *held == id)
            .map(|at| at + 1)
    }

    /// The place in the list of stored index `stored`; `None` for the base and past the end.
    fn slot(&self, stored: usize) -> Option<usize> {
        stored.checked_sub(1).filter(|at| *at < self.0.len())
    }

    /// Follows the layers through `change`, then brings the list to `zones` entries, so it can
    /// never disagree with the pattern. New layers are numbered from `next`.
    pub fn follow(&mut self, change: Remap, zones: usize, next: &mut i32) {
        match change {
            Remap::Keep => {}
            Remap::Clear => self.0.clear(),
            Remap::Insert(stored) => {
                if let Some(at) = stored.checked_sub(1) {
                    let at = at.min(self.0.len());
                    self.0.insert(at, LayerId::fresh(next));
                }
            }
            Remap::Remove(stored) => {
                if let Some(at) = self.slot(stored) {
                    self.0.remove(at);
                }
            }
            Remap::Move { from, to } => {
                if let (Some(at), Some(to)) = (self.slot(from), to.checked_sub(1)) {
                    let id = self.0.remove(at);
                    self.0.insert(to.min(self.0.len()), id);
                }
            }
        }
        self.0.truncate(zones);
        while self.0.len() < zones {
            self.0.push(LayerId::fresh(next));
        }
    }
}

/// The layers hidden in the preview, by their number (the base cannot be hidden).
///
/// A mark of a
/// removed layer stays, so the layer is hidden again when Undo brings it back. Session-only:
/// nothing here is saved, and the pattern itself is never changed by it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Hidden(Vec<LayerId>);

impl Hidden {
    /// Whether the layer `id` is hidden.
    #[must_use]
    pub fn contains(&self, id: LayerId) -> bool {
        self.0.contains(&id)
    }

    /// Hides the layer `id`, or shows it again when it is hidden; the base is never hidden.
    pub fn toggle(&mut self, id: LayerId) {
        if id == LayerId::BASE {
            return;
        }
        if let Some(at) = self.0.iter().position(|hidden| *hidden == id) {
            self.0.remove(at);
        } else {
            self.0.push(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_the_stored_order_upside_down() {
        // Two zones besides the base: rows are Zone 2, Zone 1, Base.
        assert_eq!(row_to_stored(0, 2), Some(2));
        assert_eq!(row_to_stored(1, 2), Some(1));
        assert_eq!(row_to_stored(2, 2), Some(0));
        assert_eq!(row_to_stored(3, 2), None);
        assert_eq!(row_to_stored(-1, 2), None);
        for stored in 0..=2 {
            assert_eq!(flip(stored_to_row(stored, 2), 2), stored);
        }
        // A pattern with only its base: the one row is the base.
        assert_eq!(row_to_stored(0, 0), Some(0));
        assert_eq!(stored_to_row(0, 0), 0);
    }

    #[test]
    fn the_base_is_always_the_last_row() {
        for zones in 0..=4 {
            assert_eq!(stored_to_row(0, zones), zones);
            assert_eq!(row_to_stored(i32::try_from(zones).unwrap(), zones), Some(0));
        }
    }

    /// Three layers numbered 1, 2, 3 and the next number.
    fn ids() -> (LayerIds, i32) {
        let mut ids = LayerIds::default();
        let mut next = 1;
        ids.follow(Remap::Clear, 3, &mut next);
        assert_eq!(next, 4);
        (ids, next)
    }

    fn numbers(ids: &LayerIds, zones: usize) -> Vec<i32> {
        (1..=zones)
            .map(|stored| ids.id_at(stored).expect("a layer").number())
            .collect()
    }

    #[test]
    fn the_numbers_follow_every_kind_of_edit() {
        let cases: [(Remap, usize, &[i32], i32); 16] = [
            (Remap::Keep, 3, &[1, 2, 3], 4),
            (Remap::Clear, 2, &[4, 5], 6),
            (Remap::Insert(1), 4, &[4, 1, 2, 3], 5),
            (Remap::Insert(4), 4, &[1, 2, 3, 4], 5),
            (Remap::Insert(9), 4, &[1, 2, 3, 4], 5),
            (Remap::Remove(2), 2, &[1, 3], 4),
            (Remap::Remove(9), 3, &[1, 2, 3], 4),
            (Remap::Move { from: 1, to: 3 }, 3, &[2, 3, 1], 4),
            (Remap::Move { from: 3, to: 1 }, 3, &[3, 1, 2], 4),
            (Remap::Move { from: 1, to: 9 }, 3, &[2, 3, 1], 4),
            (Remap::Move { from: 9, to: 1 }, 3, &[1, 2, 3], 4),
            (Remap::Remove(0), 3, &[1, 2, 3], 4),
            (Remap::Move { from: 0, to: 2 }, 3, &[1, 2, 3], 4),
            (Remap::Move { from: 2, to: 0 }, 3, &[1, 2, 3], 4),
            (Remap::Keep, 2, &[1, 2], 4),
            (Remap::Keep, 4, &[1, 2, 3, 4], 5),
        ];
        for (change, zones, expected, after) in cases {
            let (mut ids, mut next) = ids();
            ids.follow(change, zones, &mut next);
            assert_eq!(numbers(&ids, zones), expected, "{change:?}");
            assert_eq!(next, after, "{change:?}");
        }

        let (mut ids, mut next) = ids();
        assert_eq!(ids.id_at(0), Some(LayerId::BASE));
        assert_eq!(ids.id_at(4), None);
        assert_eq!(ids.index_of(LayerId::BASE), Some(0));
        let second = ids.id_at(2).expect("a layer");
        ids.follow(Remap::Move { from: 1, to: 3 }, 3, &mut next);
        assert_eq!(ids.index_of(second), Some(1));
        ids.follow(Remap::Remove(1), 2, &mut next);
        assert_eq!(ids.index_of(second), None);
    }

    #[test]
    fn the_base_is_never_hidden_and_a_mark_stays_with_its_number() {
        let (mut ids, mut next) = ids();
        let second = ids.id_at(2).expect("a layer");
        let mut hidden = Hidden::default();
        hidden.toggle(LayerId::BASE);
        assert!(!hidden.contains(LayerId::BASE));
        hidden.toggle(second);
        hidden.toggle(second);
        assert!(!hidden.contains(second));
        hidden.toggle(second);
        ids.follow(Remap::Remove(2), 2, &mut next);
        assert_eq!(ids.index_of(second), None);
        assert!(hidden.contains(second));
    }
}
