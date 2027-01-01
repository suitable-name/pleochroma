//! The size and a hash of the pixels of one image pair: what polling compares, so a poll copies
//! no pixel. The pixels are copied once, when the poll has settled.

/// Sizes and FNV-1a hashes of a before and an after image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signature {
    before: ((u32, u32), u64),
    after: ((u32, u32), u64),
}

impl Signature {
    /// The signature of the pair (`before` and `after` as RGBA bytes with their sizes).
    #[must_use]
    pub fn of(
        before_size: (u32, u32),
        before: &[u8],
        after_size: (u32, u32),
        after: &[u8],
    ) -> Self {
        Self {
            before: (before_size, fnv1a(before)),
            after: (after_size, fnv1a(after)),
        }
    }

    /// Whether both images differ from those of `other`.
    #[must_use]
    pub fn both_differ_from(&self, other: &Self) -> bool {
        self.before != other.before && self.after != other.after
    }
}

/// The last signature with the stamp it was read at.
///
/// While the stamp stays equal the pixels are the same, so a poll converts and hashes nothing. A
/// stamp that never compares equal only costs the conversion, never a wrong answer.
#[derive(Debug)]
pub struct Cached<T> {
    last: Option<(T, Signature)>,
}

impl<T> Default for Cached<T> {
    fn default() -> Self {
        Self { last: None }
    }
}

impl<T: PartialEq> Cached<T> {
    /// The signature for `stamp`: the cached one when `stamp` is the last one, else `compute`d.
    ///
    /// # Errors
    ///
    /// The error of `compute`.
    pub fn read(
        &mut self,
        stamp: T,
        compute: impl FnOnce() -> Result<Signature, String>,
    ) -> Result<Signature, String> {
        if let Some((seen, signature)) = &self.last
            && *seen == stamp
        {
            return Ok(*signature);
        }
        let signature = compute()?;
        self.last = Some((stamp, signature));
        Ok(signature)
    }
}

/// FNV-1a of `bytes`.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
