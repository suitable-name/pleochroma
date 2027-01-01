//! What the unit tests of the zone code share: the one seeded noise source of the color-fit
//! tests (`SplitMix64` with Box-Muller normals).

pub(super) use crate::rough_plan::colour_fit::test_rng::Noise as Rng;
