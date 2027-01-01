//! The index-wheel comparison every reader of a design's facet positions shares.

/// Two index-wheel positions this close are the same facet.
pub const SAME_INDEX_EPSILON: f64 = 1e-6;

/// Whether two index-wheel positions are the same.
///
/// They differ by less than [`SAME_INDEX_EPSILON`] after both are reduced modulo `gear` (a
/// position at the gear is the position `0`). `gear` is the tooth count, at least one.
#[must_use]
pub fn same_wheel_position(a: f64, b: f64, gear: f64) -> bool {
    let diff = (a - b).rem_euclid(gear.max(1.0));
    diff.min(gear.max(1.0) - diff) < SAME_INDEX_EPSILON
}

#[cfg(test)]
mod tests {
    use super::*;

    /// VAULT-SURFACE-GEAR: a position at the gear is the position 0, positions repeat every
    /// gear, and a gear below one counts as one.
    #[test]
    fn a_position_at_the_gear_is_the_position_zero() {
        assert!(same_wheel_position(0.0, 96.0, 96.0));
        assert!(same_wheel_position(96.0, 0.0, 96.0));
        assert!(!same_wheel_position(1.0, 0.0, 96.0));
        assert!(same_wheel_position(192.0, 0.0, 96.0));
        assert!(same_wheel_position(-96.0, 0.0, 96.0));
        assert!(same_wheel_position(24.0, 24.0 + 5e-7, 96.0));
        assert!(!same_wheel_position(24.0, 24.0 + 2e-6, 96.0));
        // Gear 0 is treated as 1: every whole position is the same one.
        assert!(same_wheel_position(0.0, 1.0, 0.0));
        assert!(!same_wheel_position(0.0, 0.5, 0.0));
    }
}
