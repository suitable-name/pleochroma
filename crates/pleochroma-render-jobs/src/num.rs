//! Cast-free number conversions shared by the modules of this crate.

use std::time::Duration;

/// The whole number `x` holds, when it is a finite number from zero up to `u32::MAX`.
///
/// The fraction is dropped (a floor, as `x` is not negative). `None` for NaN, infinity, a
/// negative number and a number past `u32::MAX`. It reads the number through
/// [`Duration::try_from_secs_f64`], which refuses exactly those, so no `as` cast is needed.
#[must_use]
pub fn whole_u32(x: f64) -> Option<u32> {
    Duration::try_from_secs_f64(x)
        .ok()
        .and_then(|seconds| u32::try_from(seconds.as_secs()).ok())
}

#[cfg(test)]
mod tests {
    use super::whole_u32;

    #[test]
    fn whole_u32_floors_and_refuses_what_is_not_a_count() {
        assert_eq!(whole_u32(0.0), Some(0));
        assert_eq!(whole_u32(-0.0), Some(0));
        assert_eq!(whole_u32(17.999), Some(17));
        assert_eq!(whole_u32(18_000.0), Some(18_000));
        assert_eq!(whole_u32(f64::from(u32::MAX)), Some(u32::MAX));
        assert_eq!(whole_u32(f64::from(u32::MAX) + 1.0), None);
        assert_eq!(whole_u32(-1.0), None);
        assert_eq!(whole_u32(f64::NAN), None);
        assert_eq!(whole_u32(f64::INFINITY), None);
        assert_eq!(whole_u32(1e300), None);
    }
}
