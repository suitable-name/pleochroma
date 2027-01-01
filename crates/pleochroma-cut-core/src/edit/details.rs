//! The edit behind one Apply of the design details: header lines, footnotes, index offset.

use super::Edit;
use crate::design::Design;

impl Design {
    /// The edit that gives the design these header lines, footnotes and index offset: only the
    /// parts that differ, as one edit. `None` when nothing differs.
    #[must_use]
    pub fn details_edit(
        &self,
        headers: Vec<String>,
        footnotes: Vec<String>,
        teeth: f64,
    ) -> Option<Edit> {
        let text = (headers != self.meta.headers || footnotes != self.meta.footnotes)
            .then_some(Edit::SetDesignText { headers, footnotes });
        let offset = (teeth.to_bits() != self.meta.gear_index_offset.to_bits())
            .then_some(Edit::SetGearIndexOffset { teeth });
        match (text, offset) {
            (Some(text), Some(offset)) => Some(Edit::Batch(vec![text, offset])),
            (text, offset) => text.or(offset),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{edit::History, preform::PreformSpec};

    #[test]
    fn details_edit_holds_only_what_differs() {
        let lines = |list: &[&str]| -> Vec<String> {
            list.iter().map(|line| (*line).to_owned()).collect()
        };
        let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
        let headers = lines(&["Old", "", "Line; two"]);
        let footnotes = lines(&["F"]);
        design.meta.headers = headers.clone();
        design.meta.footnotes = footnotes.clone();
        design.meta.gear_index_offset = 0.25;
        let other = lines(&["New"]);
        let text = |headers: &[String], footnotes: &[String]| Edit::SetDesignText {
            headers: headers.to_vec(),
            footnotes: footnotes.to_vec(),
        };
        let edit = |headers: &[String], footnotes: &[String], teeth: f64| {
            design.details_edit(headers.to_vec(), footnotes.to_vec(), teeth)
        };

        assert_eq!(edit(&headers, &footnotes, 0.25), None);
        assert_eq!(
            edit(&other, &footnotes, 0.25),
            Some(text(&other, &footnotes))
        );
        assert_eq!(edit(&headers, &other, 0.25), Some(text(&headers, &other)));
        assert_eq!(
            edit(&headers, &footnotes, 0.5),
            Some(Edit::SetGearIndexOffset { teeth: 0.5 })
        );
        let both = Edit::Batch(vec![
            text(&other, &footnotes),
            Edit::SetGearIndexOffset { teeth: 0.5 },
        ]);
        assert_eq!(edit(&other, &footnotes, 0.5), Some(both.clone()));

        let mut unturned = design.clone();
        unturned.meta.gear_index_offset = 0.0;
        assert_eq!(
            unturned.details_edit(headers, footnotes.clone(), -0.0),
            Some(Edit::SetGearIndexOffset { teeth: -0.0 })
        );

        let reversed = Edit::Batch(vec![
            Edit::SetGearIndexOffset { teeth: 0.5 },
            text(&other, &footnotes),
        ]);
        for batch in [&both, &reversed] {
            assert_eq!(batch.describe(&design), "Change design details");
        }
        let before = design.clone();
        let mut edited = design.clone();
        let mut history = History::new();
        history
            .apply(&mut edited, both)
            .expect("the batch applies");
        assert!(history.undo(&mut edited).unwrap());
        assert_eq!(edited, before);
        assert!(!history.can_undo(), "one step");
    }
}
