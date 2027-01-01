//! Adapter-free checks of the samples the echo checks send.

use super::{diff_bytes, transport_echo_sample};

/// The transport echo sends three distinct lanes of the axis (2, 3, 6) / 7 and a zero
/// fourth at offset 128, so an echo with swapped lanes differs from what was sent.
#[test]
fn the_transport_echo_sends_a_distinct_sky_axis() {
    let sample = transport_echo_sample();
    let sent = bytemuck::bytes_of(&sample);
    let lanes = [2.0_f32 / 7.0, 3.0 / 7.0, 6.0 / 7.0, 0.0];
    assert_eq!(sent.len(), 144);
    assert_eq!(&sent[128..144], bytemuck::bytes_of(&lanes));

    let mut swapped = sample;
    swapped.sky_axis.swap(0, 2);
    let mismatches = diff_bytes(sent, bytemuck::bytes_of(&swapped));
    assert!(!mismatches.is_empty(), "swapped x and z echo unnoticed");
    assert!(
        mismatches
            .iter()
            .all(|m| (128..132).contains(&m.offset) || (136..140).contains(&m.offset)),
        "{mismatches:?}"
    );
}
