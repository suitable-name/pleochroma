//! Deterministic per-texel and per-chunk random streams.

const MAP_SEED: u64 = 0x8e72_5b19_6a4d_c3f1;
/// Seed of the gather streams; unrelated to `MAP_SEED` so texel `i` and chunk `i` never share a
/// stream.
const TEXEL_SEED: u64 = 0x2c1b_3c6d_a5f0_7e49;
const STRIDE: u64 = 0x9e37_79b9_7f4a_7c15;

/// Deterministic stream for one texel or photon chunk. The streams of different indices are
/// independent, and the texel streams are independent of the chunk streams (separate seeds), so
/// the gather and the photons of equal index are not correlated.
pub(super) struct SplitMix64(u64);

impl SplitMix64 {
    /// Seeds a photon-chunk stream by its stable chunk index.
    pub(super) const fn for_chunk(index: u64) -> Self {
        Self(MAP_SEED ^ index.wrapping_mul(STRIDE))
    }
    /// Independent band-stratum rotation stream.
    pub(super) const fn for_band(index: u64) -> Self {
        Self(0xd67f_834b_90c1_e539 ^ index.wrapping_mul(STRIDE))
    }

    /// Optical decisions are independent of emission and previous paths' random draw counts.
    pub(super) const fn for_path(chunk: u64, index: u64) -> Self {
        let mut path = Self(0x9f53_d018_b81e_a2f7 ^ index.wrapping_mul(STRIDE));
        Self(path.next_u64() ^ chunk.wrapping_mul(STRIDE))
    }

    /// Seeds a gather stream by the texel's row-major index (a different seed than the chunk
    /// streams).
    pub(super) const fn for_texel(index: u64) -> Self {
        Self(TEXEL_SEED ^ index.wrapping_mul(STRIDE))
    }
    pub(super) const fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(STRIDE);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    /// Returns a uniform value in [0, 1) using 24 random bits.
    pub(super) const fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 * (1.0 / 16_777_216.0)
    }
    /// Returns a uniform value in [0, 1) using 53 random bits.
    pub(super) const fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }
}

#[cfg(test)]
mod tests {
    use super::SplitMix64;

    /// The gather stream of texel `i` and the photon stream of chunk `i` are separate
    /// streams (no draw of the first window matches), and different indices differ within each
    /// family. Fails when `for_texel(i)` is `for_chunk(i)`.
    #[test]
    fn texel_i_and_chunk_i_do_not_share_a_stream_and_other_indices_differ() {
        for index in [0_u64, 1, 7, 4096, u64::MAX] {
            let mut texel = SplitMix64::for_texel(index);
            let mut chunk = SplitMix64::for_chunk(index);
            for _ in 0..8 {
                assert_ne!(texel.next_u64(), chunk.next_u64(), "index {index}");
            }
        }
        let mut first = SplitMix64::for_chunk(3);
        let mut second = SplitMix64::for_chunk(4);
        assert_ne!(first.next_u64(), second.next_u64());
        let mut first = SplitMix64::for_texel(3);
        let mut second = SplitMix64::for_texel(4);
        assert_ne!(first.next_u64(), second.next_u64());
    }
}
