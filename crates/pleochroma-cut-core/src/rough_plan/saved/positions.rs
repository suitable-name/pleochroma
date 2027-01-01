//! Moving the choices of the layouts on screen to the layouts a save stores.
//!
//! A save may leave layouts out, so a choice keyed by a layout's row on screen has to follow
//! that layout to its new position in the file.

use super::dto::PoseChoiceDto;
use crate::rough_plan::orientation::StoneChoice;
use std::collections::BTreeMap;

/// The stone choices of the layouts on screen, moved to the layouts a save stores.
///
/// `ranks` lists, for each stored layout in file order, the 1-based rank it had on screen. A
/// choice for a layout left out is dropped.
#[must_use]
pub fn remap_stone_choices(
    stones: &BTreeMap<(u32, u32), StoneChoice>,
    ranks: &[usize],
) -> BTreeMap<(u32, u32), StoneChoice> {
    let mut moved = BTreeMap::new();
    for (row, saved) in moves(ranks) {
        for (&(_, stone), choice) in stones.range((row, 0)..=(row, u32::MAX)) {
            moved.insert((saved, stone), choice.clone());
        }
    }
    moved
}

/// [`remap_stone_choices`] for the pose choices of a plan file.
#[must_use]
pub fn remap_pose_choices(choices: &[PoseChoiceDto], ranks: &[usize]) -> Vec<PoseChoiceDto> {
    moves(ranks)
        .flat_map(|(row, saved)| {
            choices
                .iter()
                .filter(move |choice| choice.layout == row)
                .map(move |&choice| PoseChoiceDto {
                    layout: saved,
                    ..choice
                })
        })
        .collect()
}

/// The row on screen and the saved position of every stored layout. A rank of 0 names no layout.
fn moves(ranks: &[usize]) -> impl Iterator<Item = (u32, u32)> + '_ {
    ranks.iter().enumerate().filter_map(|(position, &rank)| {
        let row = u32::try_from(rank.checked_sub(1)?).ok()?;
        let saved = u32::try_from(position).ok()?;
        Some((row, saved))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stone(pose: u8) -> StoneChoice {
        StoneChoice {
            pose,
            ..StoneChoice::default()
        }
    }

    const fn pose(layout: u32, stone: u32, pose: u8) -> PoseChoiceDto {
        PoseChoiceDto {
            layout,
            stone,
            pose,
        }
    }

    #[test]
    fn choices_move_with_the_saved_layouts() {
        let stones = BTreeMap::from([((0, 0), stone(1)), ((1, 4), stone(2)), ((2, 1), stone(3))]);
        let poses = [pose(0, 0, 1), pose(1, 4, 2), pose(2, 1, 3)];
        let rows: [(&[usize], Vec<PoseChoiceDto>); 6] = [
            (&[3, 1], vec![pose(0, 1, 3), pose(1, 0, 1)]),
            (&[1, 2, 3], poses.to_vec()),
            (&[2, 2], vec![pose(0, 4, 2), pose(1, 4, 2)]),
            (&[], Vec::new()),
            (&[9], Vec::new()),
            (&[0], Vec::new()),
        ];
        for (ranks, expected) in rows {
            let wanted: BTreeMap<(u32, u32), StoneChoice> = expected
                .iter()
                .map(|choice| ((choice.layout, choice.stone), stone(choice.pose)))
                .collect();
            assert_eq!(remap_stone_choices(&stones, ranks), wanted, "{ranks:?}");
            assert_eq!(remap_pose_choices(&poses, ranks), expected, "{ranks:?}");
        }
        assert_eq!(
            remap_stone_choices(&BTreeMap::new(), &[1]),
            BTreeMap::new()
        );
        assert_eq!(remap_pose_choices(&[], &[1]), [] as [PoseChoiceDto; 0]);
    }
}
