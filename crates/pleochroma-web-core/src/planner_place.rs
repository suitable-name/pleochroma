//! Where the cutter was in the Rough Planner's list of layouts.

/// Where the cutter was in the list of layouts: the layout, its design row and the open card, -1 for none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListPlace {
    /// The selected layout.
    pub result: i32,
    /// The selected design row of that layout.
    pub group: i32,
    /// The layout whose card is open.
    pub expanded: i32,
}

impl ListPlace {
    /// No layout, design row or card.
    pub const NONE: Self = Self {
        result: -1,
        group: -1,
        expanded: -1,
    };

    /// The place in a list of `layouts` layouts: what it no longer has is -1, and a design row needs its layout.
    #[must_use]
    pub fn within(self, layouts: usize) -> Self {
        let there = |index: i32| usize::try_from(index).is_ok_and(|index| index < layouts);
        let result = if there(self.result) { self.result } else { -1 };
        Self {
            result,
            group: if result < 0 { -1 } else { self.group },
            expanded: if there(self.expanded) {
                self.expanded
            } else {
                -1
            },
        }
    }
}

impl Default for ListPlace {
    fn default() -> Self {
        Self::NONE
    }
}

#[cfg(test)]
mod tests;
