//! The block "Where the light goes" of the shared rating wording, as the kit's struct, and
//! the rows of "For comparison" as the popover's.

use crate::{FigureNote, PleoLight, PleoLightCell, PleoLightKey, PleoLightState};
use pleochroma_editor::rating::{LightBlock, LightKey, LightView};
use slint::{Model, ModelRc, VecModel};

#[cfg(test)]
thread_local! {
    /// How often this thread built a struct or a model for the kit (a test seam).
    static BUILT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// `block` as the kit's `PleoLightBudget` takes it.
#[must_use]
pub fn pleo_light(block: &LightBlock) -> PleoLight {
    #[cfg(test)]
    {
        BUILT.set(BUILT.get() + 1);
    }
    let (state, shares, keys, line) = match &block.view {
        LightView::Unavailable => (PleoLightState::Unavailable, Vec::new(), Vec::new(), ""),
        LightView::Budget { shares, keys } => {
            let keys = keys
                .iter()
                .map(|key| PleoLightKey {
                    kind: i32::from(key.share),
                    name: key.name.into(),
                    value: key.value.as_str().into(),
                })
                .collect();
            (PleoLightState::Budget, shares.to_vec(), keys, "")
        }
        LightView::Line(line) => (PleoLightState::Line, Vec::new(), Vec::new(), line.as_str()),
    };
    let ladder: Vec<PleoLightCell> = block
        .ladder
        .iter()
        .map(|cell| PleoLightCell {
            top: cell.top.into(),
            bottom: cell.bottom.into(),
            value: cell.value.as_str().into(),
            marked: cell.marked,
        })
        .collect();
    PleoLight {
        state,
        shares: ModelRc::new(VecModel::from(shares)),
        keys: ModelRc::new(VecModel::from(keys)),
        line: line.into(),
        ladder: ModelRc::new(VecModel::from(ladder)),
    }
}

/// The struct to write for `block`, or `None` while `current` already says the same.
///
/// The models of a struct are compared by identity, so writing an equal block again would
/// rebuild the block on every frame.
#[must_use]
pub(super) fn changed_light(current: &PleoLight, block: &LightBlock) -> Option<PleoLight> {
    (!shows(current, block)).then(|| pleo_light(block))
}

/// Whether `current` already says what `block` says; builds nothing.
fn shows(current: &PleoLight, block: &LightBlock) -> bool {
    let (state, shares, keys, line): (_, &[f32], &[LightKey], &str) = match &block.view {
        LightView::Unavailable => (PleoLightState::Unavailable, &[], &[], ""),
        LightView::Budget { shares, keys } => (PleoLightState::Budget, shares, keys, ""),
        LightView::Line(line) => (PleoLightState::Line, &[], &[], line),
    };
    current.state == state
        && current.line == line
        && current.shares.iter().eq(shares.iter().copied())
        && current.keys.row_count() == keys.len()
        && current.keys.iter().zip(keys).all(|(shown, key)| {
            shown.kind == i32::from(key.share)
                && shown.name == key.name
                && shown.value == key.value.as_str()
        })
        && current.ladder.row_count() == block.ladder.len()
        && current.ladder.iter().zip(&block.ladder).all(|(shown, cell)| {
            shown.top == cell.top
                && shown.bottom == cell.bottom
                && shown.value == cell.value.as_str()
                && shown.marked == cell.marked
        })
}

/// `rows` (each its text and its tooltip) as the popover takes them.
#[must_use]
pub fn figure_notes(rows: &[(String, String)]) -> ModelRc<FigureNote> {
    #[cfg(test)]
    {
        BUILT.set(BUILT.get() + 1);
    }
    let rows: Vec<FigureNote> = rows
        .iter()
        .map(|(text, tip)| FigureNote {
            text: text.as_str().into(),
            tip: tip.as_str().into(),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// The model to write for `rows`, or `None` while `current` already holds them.
#[must_use]
pub(super) fn changed_notes(
    current: &ModelRc<FigureNote>,
    rows: &[(String, String)],
) -> Option<ModelRc<FigureNote>> {
    let same = current.row_count() == rows.len()
        && current
            .iter()
            .zip(rows)
            .all(|(shown, (text, tip))| shown.text == text.as_str() && shown.tip == tip.as_str());
    (!same).then(|| figure_notes(rows))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::rating::LadderCell;

    fn block() -> LightBlock {
        LightBlock {
            view: LightView::Budget {
                shares: [40.0, 5.0, 20.0, 34.9, 0.04, 0.06],
                keys: vec![LightKey {
                    share: 2,
                    name: "Head shadow",
                    value: "20.0".to_owned(),
                }],
            },
            ladder: vec![LadderCell {
                top: "No",
                bottom: "head",
                value: "50.0".to_owned(),
                marked: true,
            }],
        }
    }

    /// `block()` with one thing changed.
    fn changed(change: impl FnOnce(&mut LightBlock)) -> LightBlock {
        let mut block = block();
        change(&mut block);
        block
    }

    /// The key list and the shares of a block that has a budget.
    fn budget(block: &mut LightBlock) -> (&mut [f32], &mut Vec<LightKey>) {
        match &mut block.view {
            LightView::Budget { shares, keys } => (shares, keys),
            other => panic!("{other:?}"),
        }
    }

    /// Fails when `changed_light` does not give exactly the struct of `block`, built once.
    fn assert_written(shown: &PleoLight, block: &LightBlock) {
        BUILT.set(0);
        let written = changed_light(shown, block).expect("a difference");
        assert_eq!(BUILT.get(), 1, "{block:?}");
        let wanted = pleo_light(block);
        assert_eq!(written.state, wanted.state);
        assert_eq!(written.line, wanted.line);
        assert!(written.shares.iter().eq(wanted.shares.iter()), "{block:?}");
        assert!(written.keys.iter().eq(wanted.keys.iter()), "{block:?}");
        assert!(written.ladder.iter().eq(wanted.ladder.iter()), "{block:?}");
    }

    /// Fails when comparing equal input builds a struct or a model, or a difference in one
    /// field is missed.
    #[test]
    fn an_unchanged_block_builds_no_model() {
        let shown = changed_light(&PleoLight::default(), &block()).expect("a first block");
        BUILT.set(0);
        assert!(changed_light(&shown, &block()).is_none());
        assert_eq!(BUILT.get(), 0);
        for other in [
            changed(|block| budget(block).0[0] = 41.0),
            changed(|block| budget(block).1[0].value = "21.0".to_owned()),
            changed(|block| budget(block).1[0].name = "Glare"),
            changed(|block| budget(block).1[0].share = 3),
            changed(|block| {
                budget(block).1.push(LightKey {
                    share: 4,
                    name: "Glare",
                    value: "5.0".to_owned(),
                });
            }),
            changed(|block| block.ladder[0].marked = false),
            changed(|block| block.ladder[0].value = "51.0".to_owned()),
            changed(|block| block.ladder.clear()),
            changed(|block| block.view = LightView::Line("x".to_owned())),
            changed(|block| block.view = LightView::Unavailable),
        ] {
            assert_written(&shown, &other);
        }
        let line = changed(|block| block.view = LightView::Line("x".to_owned()));
        let shown_line = changed_light(&shown, &line).expect("a line");
        let other_line = changed(|block| block.view = LightView::Line("y".to_owned()));
        assert_written(&shown_line, &other_line);

        let row = |text: &str, tip: &str| (text.to_owned(), tip.to_owned());
        let rows = [row("text", "tip")];
        let notes = changed_notes(&ModelRc::default(), &rows).expect("a first row");
        BUILT.set(0);
        assert!(changed_notes(&notes, &rows).is_none());
        assert_eq!(BUILT.get(), 0);
        for other in [
            vec![row("other", "tip")],
            vec![row("text", "other")],
            vec![row("text", "tip"), row("more", "tip")],
            Vec::new(),
        ] {
            BUILT.set(0);
            let written = changed_notes(&notes, &other).expect("a difference");
            assert_eq!(BUILT.get(), 1, "{other:?}");
            assert!(written.iter().eq(figure_notes(&other).iter()), "{other:?}");
        }
    }

    /// Fails when text and tooltip are exchanged, equal rows are written again, or rows
    /// that went stay.
    #[test]
    fn the_comparison_rows_reach_the_popover_once() {
        let rows = [("text".to_owned(), "tip".to_owned())];
        let shown = changed_notes(&ModelRc::default(), &rows).expect("a first row");
        let row = shown.row_data(0).expect("one row");
        assert_eq!((row.text.as_str(), row.tip.as_str()), ("text", "tip"));
        assert!(changed_notes(&shown, &rows).is_none(), "nothing changed");
        let gone = changed_notes(&shown, &[]).expect("the row went");
        assert_eq!(gone.row_count(), 0);
    }

    /// Fails when a field is lost on the way to the kit, or an equal block is written again.
    #[test]
    fn the_block_reaches_the_kit_once() {
        let shown = changed_light(&PleoLight::default(), &block()).expect("a first block");
        assert_eq!(shown.state, PleoLightState::Budget);
        assert_eq!(shown.shares.row_count(), 6);
        let key = shown.keys.row_data(0).expect("one key");
        assert_eq!(
            (key.kind, key.name.as_str(), key.value.as_str()),
            (2, "Head shadow", "20.0")
        );
        let cell = shown.ladder.row_data(0).expect("one cell");
        assert_eq!(
            (cell.top.as_str(), cell.bottom.as_str(), cell.marked),
            ("No", "head", true)
        );
        assert!(changed_light(&shown, &block()).is_none(), "nothing changed");
        let gone = changed_light(&shown, &LightBlock::default()).expect("the block went");
        assert_eq!(gone.state, PleoLightState::Unavailable);
        assert_eq!(gone.shares.row_count(), 0);
    }
}
