//! The ordered passes in which a facet's outline is drawn, one definition for the Solid raster
//! and the diagram.
//!
//! Outlines are drawn in passes, ordinary facets first, so that a later pass wins a shared
//! edge: the highlight of a facet is never half-overpainted by the dark edge of its neighbour.
//! Ordered least to most important to still be visible: hover is the most transient overlay;
//! `SelectedFacet` and `Provisional` are the ones a cutter most needs to keep seeing.
//! The moved outline sits below every selection color.

/// One thing a facet can be marked as, for [`FacetMarks`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Part of a selected tier.
    Selected,
    /// The hovered facet.
    Hovered,
    /// The single selected facet.
    SelectedFacet,
    /// Listed in the multi-selection.
    MultiSelected,
    /// Its tier's mast moved during the drag in progress.
    Moved,
    /// Part of the provisional (uncommitted) slice tier.
    Provisional,
}

impl Mark {
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// The marks of one facet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FacetMarks(u8);

impl FacetMarks {
    /// The marks with `mark` set to `on`.
    #[must_use]
    pub const fn with(self, mark: Mark, on: bool) -> Self {
        if on {
            Self(self.0 | mark.bit())
        } else {
            Self(self.0 & !mark.bit())
        }
    }

    /// Whether `mark` is set.
    #[must_use]
    pub const fn has(self, mark: Mark) -> bool {
        self.0 & mark.bit() != 0
    }
}

/// The facet highlights of a style, as [`FacetMarks`] are read from them: the same fields the
/// Solid raster's style and the diagram's style both carry, read by one function.
#[derive(Debug, Clone, Copy)]
pub struct MarkSource<'a> {
    /// Per facet: part of a selected tier.
    pub selected: &'a [bool],
    /// The hovered facet.
    pub hovered: Option<u32>,
    /// The single selected facet.
    pub selected_facet: Option<u32>,
    /// The multi-selection.
    pub multi_selected: &'a [u32],
    /// The facets whose tier's mast moved during the drag in progress.
    pub moved: &'a [u32],
    /// The provisional slice tier's facets.
    pub provisional: &'a [u32],
}

impl MarkSource<'_> {
    /// The marks of facet `id`.
    #[must_use]
    pub fn marks_of(&self, id: u32) -> FacetMarks {
        let index = id as usize;
        FacetMarks::default()
            .with(
                Mark::Selected,
                self.selected.get(index).copied().unwrap_or(false),
            )
            .with(Mark::Hovered, self.hovered == Some(id))
            .with(Mark::SelectedFacet, self.selected_facet == Some(id))
            .with(Mark::MultiSelected, self.multi_selected.contains(&id))
            .with(Mark::Moved, self.moved.contains(&id))
            .with(Mark::Provisional, self.provisional.contains(&id))
    }
}

/// Which of the ordered outline passes an edge segment belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgePass {
    /// None of the below: the plain edge color, drawn first.
    Ordinary,
    /// The one hovered facet.
    Hovered,
    /// A facet whose tier moved during a drag, not selected: a selection highlight still wins
    /// its edges.
    Moved,
    /// A facet of the multi-selection, not otherwise highlighted.
    MultiSelected,
    /// A selected tier, not otherwise highlighted.
    Selected,
    /// The one selected facet, a stronger identification than the tier-level `Selected`.
    SelectedFacet,
    /// The provisional slice tier: drawn last and widest, so it wins every shared edge.
    Provisional,
}

impl EdgePass {
    /// Every pass, in drawing order.
    pub const ORDER: [Self; 7] = [
        Self::Ordinary,
        Self::Hovered,
        Self::Moved,
        Self::MultiSelected,
        Self::Selected,
        Self::SelectedFacet,
        Self::Provisional,
    ];

    /// Whether a facet with `marks` is outlined in this pass.
    #[must_use]
    pub const fn draws(self, marks: FacetMarks) -> bool {
        let selected = marks.has(Mark::Selected);
        let hovered = marks.has(Mark::Hovered);
        let selected_facet = marks.has(Mark::SelectedFacet);
        let multi = marks.has(Mark::MultiSelected);
        let moved = marks.has(Mark::Moved);
        let provisional = marks.has(Mark::Provisional);
        match self {
            Self::Ordinary => {
                !(selected || hovered || selected_facet || moved || provisional || multi)
            }
            Self::Hovered => hovered && !selected_facet,
            Self::Moved => moved && !selected && !selected_facet && !provisional,
            Self::MultiSelected => multi && !selected && !selected_facet,
            Self::Selected => selected && !selected_facet,
            Self::SelectedFacet => selected_facet,
            Self::Provisional => provisional,
        }
    }

    /// The stroke width of this pass, in pixels: every highlight is wider than the ordinary edge.
    #[must_use]
    pub const fn width(self) -> i32 {
        match self {
            Self::Ordinary => 1,
            Self::SelectedFacet | Self::Provisional => 3,
            _ => 2,
        }
    }

    /// The bit of this pass in a [`PassSet`]: its position in [`Self::ORDER`].
    const fn bit(self) -> u8 {
        1 << self as u8
    }

    /// Every pass that outlines a facet with `marks`, found once: the same set as asking
    /// [`Self::draws`] of each pass in [`Self::ORDER`].
    #[must_use]
    pub const fn classify(marks: FacetMarks) -> PassSet {
        let mut bits = 0u8;
        let mut index = 0;
        while index < Self::ORDER.len() {
            let pass = Self::ORDER[index];
            if pass.draws(marks) {
                bits |= pass.bit();
            }
            index += 1;
        }
        PassSet(bits)
    }
}

/// The passes that outline one facet, from [`EdgePass::classify`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PassSet(u8);

impl PassSet {
    /// Whether the facet is outlined in `pass`.
    #[must_use]
    pub const fn contains(self, pass: EdgePass) -> bool {
        self.0 & pass.bit() != 0
    }
}

#[cfg(test)]
mod tests {
    use super::{EdgePass, FacetMarks, Mark};

    /// Facet classification: `classify` is the set of passes whose `draws` is true, for
    /// every combination of the six marks (the seven-pass predicate order it replaces).
    #[test]
    fn classify_equals_asking_every_pass_for_every_mark_combination() {
        const MARKS: [Mark; 6] = [
            Mark::Selected,
            Mark::Hovered,
            Mark::SelectedFacet,
            Mark::MultiSelected,
            Mark::Moved,
            Mark::Provisional,
        ];
        for combination in 0u32..(1 << MARKS.len()) {
            let marks = MARKS
                .iter()
                .enumerate()
                .fold(FacetMarks::default(), |acc, (i, &mark)| {
                    acc.with(mark, (combination >> i) & 1 == 1)
                });
            let set = EdgePass::classify(marks);
            for pass in EdgePass::ORDER {
                assert_eq!(
                    set.contains(pass),
                    pass.draws(marks),
                    "marks {combination:06b}, pass {pass:?}"
                );
            }
        }
    }

    /// The moved outline lies below every selection color; provisional wins everything.
    #[test]
    fn the_moved_pass_precedes_every_selection_pass() {
        let position = |pass| EdgePass::ORDER.iter().position(|&p| p == pass);
        assert!(position(EdgePass::Moved) < position(EdgePass::MultiSelected));
        assert!(position(EdgePass::Moved) < position(EdgePass::Selected));
        assert!(position(EdgePass::Moved) < position(EdgePass::SelectedFacet));
        assert_eq!(position(EdgePass::Provisional), Some(6));
    }

    #[test]
    fn a_facet_in_several_marks_is_drawn_by_the_expected_passes() {
        let both = FacetMarks::default()
            .with(Mark::Moved, true)
            .with(Mark::MultiSelected, true);
        let drawn: Vec<EdgePass> = EdgePass::ORDER
            .into_iter()
            .filter(|pass| pass.draws(both))
            .collect();
        assert_eq!(drawn, [EdgePass::Moved, EdgePass::MultiSelected]);
        let plain = FacetMarks::default();
        assert!(EdgePass::Ordinary.draws(plain));
        assert!(!EdgePass::Ordinary.draws(plain.with(Mark::Provisional, true)));
        let cleared = both.with(Mark::Moved, false);
        assert!(!cleared.has(Mark::Moved) && cleared.has(Mark::MultiSelected));
    }
}
