//! A custom material's body color in the shape another optical character needs.

use pleochroma::optics::{
    absorption::is_clear_ray_row,
    materials::{OpticalCharacter, variants::MAX_VARIANT_BANDS},
};

use super::RayBandRows;

/// A custom material's body color as band rows: one color, or one row set per ray.
#[derive(Debug, Clone, PartialEq)]
pub enum DirectionRows {
    /// The rows of the one color of a material that looks the same in every direction.
    Single(Vec<[f32; 3]>),
    /// The rows of each direction.
    PerRay(RayBandRows),
}

/// `rays` in the form a material of `character` can carry. `None` when the mean of the
/// directions needs more bands than a material holds.
///
/// Rows that fit are unchanged. A biaxial material takes the color along the axis for a missing
/// middle direction, a uniaxial one drops the middle direction, and an isotropic one takes the
/// mean of the directions.
#[must_use]
pub fn rows_for_character(
    rays: &RayBandRows,
    character: OpticalCharacter,
) -> Option<DirectionRows> {
    if rays.fits(character) {
        return Some(DirectionRows::PerRay(rays.clone()));
    }
    let beta = match character {
        OpticalCharacter::Isotropic => return mean_rows(rays).map(DirectionRows::Single),
        OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative => {
            Some(rays.o.clone())
        }
        OpticalCharacter::UniaxialPositive | OpticalCharacter::UniaxialNegative => None,
    };
    Some(DirectionRows::PerRay(RayBandRows {
        o: rays.o.clone(),
        e: rays.e.clone(),
        beta,
    }))
}

/// The mean color of the directions of `rays`: rows of the same centre and width are added up,
/// each by its direction's share, and the others stand side by side. A clear row adds nothing,
/// and its direction still counts. `None` past [`MAX_VARIANT_BANDS`] rows.
fn mean_rows(rays: &RayBandRows) -> Option<Vec<[f32; 3]>> {
    let divisor = if rays.beta.is_some() { 3.0 } else { 2.0 };
    let mut mean: Vec<[f32; 3]> = Vec::new();
    let directions = [Some(&rays.o), rays.beta.as_ref(), Some(&rays.e)];
    for rows in directions.into_iter().flatten() {
        for row in rows.iter().filter(|row| !is_clear_ray_row(row)) {
            let share = row[2] / divisor;
            if let Some(held) = mean.iter_mut().find(|held| {
                held[0].to_bits() == row[0].to_bits() && held[1].to_bits() == row[1].to_bits()
            }) {
                held[2] += share;
            } else {
                mean.push([row[0], row[1], share]);
            }
        }
    }
    (mean.len() <= MAX_VARIANT_BANDS).then_some(mean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::absorption::CLEAR_RAY_ROW;

    const A: [f32; 3] = [460.0, 2500.0, 0.25];
    const B: [f32; 3] = [460.0, 2500.0, 0.75];
    const C: [f32; 3] = [540.0, 2500.0, 0.5];

    fn rays(o: &[[f32; 3]], beta: Option<&[[f32; 3]]>, e: &[[f32; 3]]) -> RayBandRows {
        RayBandRows {
            o: o.to_vec(),
            e: e.to_vec(),
            beta: beta.map(<[[f32; 3]]>::to_vec),
        }
    }

    /// `count` rows with centres of their own, from `first` up.
    fn spread(first: u16, count: u16) -> Vec<[f32; 3]> {
        (first..first + count)
            .map(|step| [10.0f32.mul_add(f32::from(step), 400.0), 2500.0, 0.5])
            .collect()
    }

    #[test]
    fn rows_are_converted_between_the_numbers_of_directions() {
        use OpticalCharacter::{
            BiaxialNegative, BiaxialPositive, Isotropic, UniaxialNegative, UniaxialPositive,
        };
        let two = rays(&[A], None, &[C]);
        let three = rays(&[A], Some(&[B]), &[C]);
        let per_ray = |rows: &RayBandRows| Some(DirectionRows::PerRay(rows.clone()));
        let single = |rows: &[[f32; 3]]| Some(DirectionRows::Single(rows.to_vec()));
        for character in [UniaxialNegative, UniaxialPositive] {
            assert_eq!(rows_for_character(&two, character), per_ray(&two));
        }
        for character in [BiaxialPositive, BiaxialNegative] {
            assert_eq!(rows_for_character(&three, character), per_ray(&three));
        }
        assert_eq!(
            rows_for_character(&two, BiaxialPositive),
            per_ray(&rays(&[A], Some(&[A]), &[C]))
        );
        assert_eq!(rows_for_character(&three, UniaxialPositive), per_ray(&two));
        assert_eq!(
            rows_for_character(&rays(&[A], None, &[B]), Isotropic),
            single(&[[460.0, 2500.0, 0.5]])
        );
        assert_eq!(
            rows_for_character(&two, Isotropic),
            single(&[[460.0, 2500.0, 0.125], [540.0, 2500.0, 0.25]])
        );
        let same = rows_for_character(&rays(&[A], Some(&[A]), &[A]), Isotropic);
        let Some(DirectionRows::Single(rows)) = same else {
            panic!("one color: {same:?}");
        };
        assert_eq!(rows.len(), 1);
        assert!((rows[0][2] - 0.25).abs() < 1e-6, "{rows:?}");
        assert_eq!(
            rows_for_character(&rays(&[A], None, &[CLEAR_RAY_ROW]), Isotropic),
            single(&[[460.0, 2500.0, 0.125]])
        );
        assert_eq!(
            rows_for_character(&rays(&[CLEAR_RAY_ROW], None, &[CLEAR_RAY_ROW]), Isotropic),
            single(&[])
        );
        let eight = rays(&spread(0, 4), None, &spread(4, 4));
        let Some(DirectionRows::Single(rows)) = rows_for_character(&eight, Isotropic) else {
            panic!("eight bands fit a material");
        };
        assert_eq!(rows.len(), 8);
        let nine = rays(&spread(0, 5), None, &spread(5, 4));
        assert_eq!(rows_for_character(&nine, Isotropic), None);
        assert_eq!(
            rows_for_character(&nine, BiaxialPositive),
            per_ray(&rays(&nine.o, Some(&nine.o), &nine.e))
        );
    }
}
