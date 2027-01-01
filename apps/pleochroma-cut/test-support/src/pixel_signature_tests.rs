//! Tests of the pixel signature the Compare capture polls with.

use super::pixel_signature::{Cached, Signature};

/// A poll whose stamp did not change converts nothing: the pixels are
/// read (counted) once per stamp, a new stamp reads again, and a failed read is not cached.
#[test]
fn a_poll_with_an_unchanged_stamp_reads_no_pixels() {
    let sig = Signature::of((1, 1), &[1, 2, 3, 4], (1, 1), &[5, 6, 7, 8]);
    let mut reads = 0;
    let mut cache = Cached::default();
    for _ in 0..5 {
        let got = cache.read(1_u32, || {
            reads += 1;
            Ok(sig)
        });
        assert_eq!(got, Ok(sig));
    }
    assert_eq!(reads, 1, "five polls of one stamp read the pixels once");
    let other = Signature::of((1, 1), &[9, 9, 9, 9], (1, 1), &[5, 6, 7, 8]);
    let got = cache.read(2_u32, || {
        reads += 1;
        Ok(other)
    });
    assert_eq!(got, Ok(other));
    assert_eq!(reads, 2);
    let failed = cache.read(3_u32, || Err("no pixels".to_owned()));
    assert_eq!(failed, Err("no pixels".to_owned()));
    let again = cache.read(3_u32, || {
        reads += 1;
        Ok(sig)
    });
    assert_eq!(again, Ok(sig));
    assert_eq!(reads, 3);
}

/// Equal pixels give equal signatures, one changed byte or a changed
/// size gives another, and `both_differ_from` needs both images to differ.
#[test]
fn a_signature_tells_equal_pixels_from_changed_ones() {
    let (a, b) = (vec![1_u8; 16], vec![2_u8; 16]);
    let base = Signature::of((2, 2), &a, (2, 2), &b);
    assert_eq!(base, Signature::of((2, 2), &a, (2, 2), &b));
    let mut changed = a.clone();
    changed[7] = 9;
    let first = Signature::of((2, 2), &changed, (2, 2), &b);
    assert_ne!(base, first);
    assert_ne!(base, Signature::of((4, 1), &a, (2, 2), &b));
    // Only the first image changed: not both.
    assert!(!first.both_differ_from(&base));
    let both = Signature::of((2, 2), &changed, (2, 2), &a);
    assert!(both.both_differ_from(&base));
}
