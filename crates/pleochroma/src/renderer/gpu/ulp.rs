//! Shared ULP-distance helper for the GPU self-tests.
//!
//! ULP (not a relative epsilon) is the right unit here: "how many representable `f32`
//! values apart are these two results" stays meaningful near zero and near large
//! magnitudes alike, unlike a relative tolerance. Sign and negative zero are handled across
//! the zero boundary; see `to_ordered`.

/// Distance, in ULP (representable `f32` steps), between two floats of any sign, including a pair
/// that straddles zero.
///
/// Ray directions and normal components in `[-1, 1]` cross zero, so sign and negative zero are
/// handled explicitly via [`to_ordered`].
///
/// A NaN on either side is `u32::MAX` apart, also from an identical NaN: a NaN never agrees.
#[must_use]
pub fn ulp_distance(a: f32, b: f32) -> u32 {
    if a.is_nan() || b.is_nan() {
        return u32::MAX;
    }
    if a.to_bits() == b.to_bits() {
        return 0;
    }
    let ai = to_ordered(a);
    let bi = to_ordered(b);
    u32::try_from(ai.abs_diff(bi)).unwrap_or(u32::MAX)
}

/// Whether `cpu`/`gpu` agree closely enough to not be a bug, under a hybrid rule: EITHER
/// their ULP distance is within `budget`, OR their absolute difference is under
/// `abs_floor`.
///
/// The second clause exists because ULP is a poor metric where a value legitimately
/// crosses (or nearly crosses) zero, or is too small to be physically meaningful.
/// Examples: `sin(x)` near a multiple of π, where CPU/GPU trig can round to opposite
/// sides of `0.0` (an absolute difference of ~1e-7 registering as billions of ULP);
/// and the CMF table deep in a wavelength tail (~1e-24), where relative precision is
/// inherently poor but the value is far below anything visibly distinguishable.
/// `abs_floor` must stay far below the error a real algebra bug produces. Each call site
/// documents its own choice.
#[must_use]
pub fn within_tolerance(cpu: f32, gpu: f32, budget: u32, abs_floor: f32) -> bool {
    ulp_distance(cpu, gpu) <= budget || (cpu - gpu).abs() < abs_floor
}

/// The statistics of a run of CPU-versus-GPU comparisons under the hybrid rule of
/// [`within_tolerance`]: a comparison inside the ULP budget is genuine and agrees, one outside it
/// that the absolute floor accepts is exempted (counted, its ULP only in the raw maximum), and
/// one outside both is over budget (its ULP is genuine).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UlpTally {
    /// How many comparisons were added.
    pub comparisons: usize,
    /// Maximum ULP distance over the comparisons that were not exempted.
    pub max_genuine_ulp: u32,
    /// Maximum ULP distance over every comparison, exempted or not.
    pub max_raw_ulp: u32,
    /// Comparisons outside the ULP budget that only the absolute floor accepts.
    pub exempted: usize,
    /// Comparisons outside both the budget and the floor.
    pub over_budget: usize,
}

impl UlpTally {
    /// Adds one comparison and returns whether it is over budget.
    pub fn add(&mut self, cpu: f32, gpu: f32, budget: u32, abs_floor: f32) -> bool {
        let ulp = ulp_distance(cpu, gpu);
        self.comparisons += 1;
        self.max_raw_ulp = self.max_raw_ulp.max(ulp);
        if ulp <= budget {
            self.max_genuine_ulp = self.max_genuine_ulp.max(ulp);
            false
        } else if (cpu - gpu).abs() < abs_floor {
            self.exempted += 1;
            false
        } else {
            self.max_genuine_ulp = self.max_genuine_ulp.max(ulp);
            self.over_budget += 1;
            true
        }
    }
}

/// Maps an `f32`'s bit pattern to a monotonically ordered `i64`. The bits are read as `i32`
/// before widening, so the sign bit is seen. Negative floats are reflected through `i32::MIN`
/// to keep the order monotonic across zero. `+0.0` and `-0.0` map to the same value, so they
/// are 0 ULP apart, matching `==`.
fn to_ordered(x: f32) -> i64 {
    let bits = x.to_bits().cast_signed();
    let ordered = if bits < 0 {
        i32::MIN.wrapping_sub(bits)
    } else {
        bits
    };
    i64::from(ordered)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tally derives the exempted count from the comparisons: a pair
    /// far apart in ULP but inside the absolute floor is exempted and raises only the raw maximum;
    /// with no such pair the two maxima are equal.
    #[test]
    fn the_tally_counts_exempted_comparisons_and_keeps_both_maxima() {
        let mut tally = UlpTally::default();
        assert!(!tally.add(1.0, 1.0, 4, 1e-4));
        assert!(
            !tally.add(0.0, 1e-9, 4, 1e-4),
            "far in ULP, inside the floor"
        );
        assert_eq!(tally.exempted, 1);
        assert_eq!((tally.max_genuine_ulp, tally.over_budget), (0, 0));
        assert!(tally.max_raw_ulp > 4);
        assert!(tally.add(1.0, 2.0, 4, 1e-4), "outside both");
        assert_eq!(tally.over_budget, 1);
        assert!(tally.max_genuine_ulp > 4);
        assert_eq!(tally.comparisons, 3);
        let mut plain = UlpTally::default();
        plain.add(1.0, 1.0, 4, 1e-4);
        assert_eq!(
            (plain.exempted, plain.max_genuine_ulp, plain.max_raw_ulp),
            (0, 0, 0)
        );
    }

    /// The docs do not describe the CMF as a polynomial or a Gaussian tail; it is a
    /// table.
    #[test]
    fn the_docs_describe_the_cmf_as_a_table() {
        let gaussian = ["Gaussian", "tail"].join(" ");
        let polynomial = ["polynomial", "`cie_1931_cmf`"].join(" ");
        // The docs above the test module: the tests name the forbidden words themselves.
        let ulp = include_str!("ulp.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("split yields the text before the test module");
        let blackbody = include_str!("environment_check/blackbody.rs");
        assert!(!ulp.contains(&gaussian), "ulp.rs describes a {gaussian}");
        assert!(!blackbody.contains(&gaussian));
        assert!(!blackbody.contains(&polynomial));
        assert!(
            !blackbody.to_lowercase().contains("polynomial"),
            "blackbody.rs describes a polynomial"
        );
        assert!(ulp.contains("table"));
    }

    #[test]
    fn identical_values_are_zero_ulp_apart() {
        assert_eq!(ulp_distance(1.0, 1.0), 0);
        assert_eq!(ulp_distance(0.0, 0.0), 0);
        assert_eq!(ulp_distance(0.0, -0.0), 0);
    }

    /// Two identical NaN bit patterns are `u32::MAX` apart, not 0.
    #[test]
    fn a_nan_is_never_close_to_anything() {
        assert_eq!(ulp_distance(f32::NAN, f32::NAN), u32::MAX);
        assert_eq!(ulp_distance(f32::NAN, 1.0), u32::MAX);
        assert_eq!(ulp_distance(1.0, f32::NAN), u32::MAX);
        assert!(!within_tolerance(f32::NAN, f32::NAN, 4, 1e-6));
    }

    #[test]
    fn adjacent_representable_floats_are_one_ulp_apart() {
        let a = 1.0f32;
        let b = f32::from_bits(a.to_bits() + 1);
        assert_eq!(ulp_distance(a, b), 1);
        assert_eq!(ulp_distance(b, a), 1);
    }

    #[test]
    fn crossing_zero_counts_the_full_step_distance() {
        let a = f32::from_bits(1); // smallest positive subnormal
        let b = -a;
        // One step to +0.0 in each direction -> 2 total.
        assert_eq!(ulp_distance(a, b), 2);
    }

    #[test]
    fn positive_zero_and_negative_zero_are_zero_ulp_apart() {
        // +0.0 and -0.0 are the same point (0 ULP), matching IEEE-754 `+0.0 == -0.0`.
        assert_eq!(ulp_distance(0.0f32, -0.0f32), 0);
        assert_eq!(ulp_distance(-0.0f32, 0.0f32), 0);
    }

    #[test]
    fn same_sign_positive_pairs_are_unaffected_by_the_fix() {
        let a = 100.0f32;
        let b = f32::from_bits(a.to_bits() + 5);
        assert_eq!(ulp_distance(a, b), 5);
        assert_eq!(ulp_distance(b, a), 5);
    }

    #[test]
    fn same_sign_negative_pairs_are_unaffected_by_the_fix() {
        let a = -100.0f32;
        let b = f32::from_bits(a.to_bits() + 5); // more negative than `a` by 5 steps
        assert_eq!(ulp_distance(a, b), 5);
        assert_eq!(ulp_distance(b, a), 5);
    }

    #[test]
    fn opposite_sign_pairs_away_from_zero_count_the_full_path_through_zero() {
        // -1.0 to 1.0: sum of the two contiguous ranges [0, 1.0] and [-1.0, -0.0].
        let steps_zero_to_one = ulp_distance(0.0f32, 1.0f32);
        let steps_neg_one_to_zero = ulp_distance(-1.0f32, -0.0f32);
        let combined = steps_zero_to_one + steps_neg_one_to_zero;
        assert_eq!(ulp_distance(-1.0f32, 1.0f32), combined);
        assert_eq!(ulp_distance(1.0f32, -1.0f32), combined);
        // 1.0 and -1.0 share the same magnitude bit pattern, so this is 2x that value.
        assert_eq!(combined, 2 * 1.0f32.to_bits());
    }

    #[test]
    fn denormals_straddling_zero_step_correctly() {
        let a = f32::from_bits(3); // 3rd smallest positive subnormal
        let b = f32::from_bits(0x8000_0002); // 2nd smallest negative subnormal
        // 3 steps from a to +0.0, 2 steps from -0.0 to b -> 5 total.
        assert_eq!(ulp_distance(a, b), 5);
        assert_eq!(ulp_distance(b, a), 5);
    }

    #[test]
    fn denormals_same_sign_step_correctly() {
        let a = f32::from_bits(2);
        let b = f32::from_bits(9);
        assert_eq!(ulp_distance(a, b), 7);
        let na = f32::from_bits(0x8000_0002);
        let nb = f32::from_bits(0x8000_0009);
        assert_eq!(ulp_distance(na, nb), 7);
    }

    #[test]
    fn values_near_f32_max_step_correctly_same_sign() {
        let max = f32::MAX;
        let one_below = f32::from_bits(max.to_bits() - 1);
        assert_eq!(ulp_distance(max, one_below), 1);

        let neg_max = -f32::MAX;
        let one_above = f32::from_bits(neg_max.to_bits() - 1); // one step toward zero
        assert_eq!(ulp_distance(neg_max, one_above), 1);
    }

    #[test]
    fn values_near_f32_max_step_correctly_opposite_sign() {
        // Full span straddling zero: twice f32::MAX's bit pattern, comfortably under u32::MAX.
        let d = ulp_distance(f32::MAX, -f32::MAX);
        let expected = 2u32 * f32::MAX.to_bits();
        assert_eq!(d, expected);
        assert_eq!(ulp_distance(-f32::MAX, f32::MAX), d);
    }
}
