//! The mean of two side records, for light that comes together at a surface.

use super::LeafPaths;

/// The mean of two records weighted by the powers of their light; the first one where both
/// powers are zero. Records are both kept or both absent.
pub(super) fn weighted(
    first: Option<LeafPaths>,
    first_power: f32,
    second: Option<LeafPaths>,
    second_power: f32,
) -> Option<LeafPaths> {
    let total = first_power + second_power;
    match (first, second) {
        (Some(one), Some(two)) if total > 0.0 => {
            let (first_share, second_share) = (first_power / total, second_power / total);
            let mix = |from_one: f32, from_two: f32| {
                let of_first = from_one * first_share;
                let of_second = from_two * second_share;
                of_first + of_second
            };
            Some(LeafPaths {
                principal: std::array::from_fn(|i| mix(one.principal[i], two.principal[i])),
                zones: std::array::from_fn(|zone| {
                    std::array::from_fn(|i| mix(one.zones[zone][i], two.zones[zone][i]))
                }),
            })
        }
        (one, two) => one.or(two),
    }
}
