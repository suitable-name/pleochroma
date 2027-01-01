//! The sample counts a live render can reach.

/// The lowest sample count of the quality slider.
const MIN_SPP: u32 = 8;
/// The highest sample count of the quality slider.
const MAX_SPP: u32 = 1024;

/// The sample count the slider really sets for a request: the power of two in 8 to 1024 nearest
/// to `requested` (a tie goes up).
///
/// A request of 300 is not rounded down to 256 unseen; the
/// caller stores this value, so every note and report names the count that is waited for.
#[must_use]
pub fn effective_spp(requested: u32) -> u32 {
    let wanted = requested.clamp(MIN_SPP, MAX_SPP);
    let low = 1_u32 << wanted.ilog2();
    let high = low.saturating_mul(2).min(MAX_SPP);
    if wanted - low < high - wanted {
        low
    } else {
        high
    }
}
