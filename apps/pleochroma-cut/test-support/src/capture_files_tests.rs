//! Tests of how the capture files know their own run folders (`capture_files`).

use super::capture_files::run_stamp;

/// An id never claims the runs of a longer id, and a name without three numbers is no run.
#[test]
fn a_run_folder_is_known_by_its_three_numbers() {
    assert_eq!(
        run_stamp("solving-1797816300654931482-3505718-74", "solving"),
        Some((1_797_816_300_654_931_482, 3_505_718, 74))
    );
    for name in [
        "solving-history-1-2-3",
        "solving-1-2",
        "solving-1-2-3-4",
        "solving-1-2-x",
        "solving",
        "other-1-2-3",
        "solving-1-99999999999-3",
    ] {
        assert_eq!(run_stamp(name, "solving"), None, "{name}");
    }
    // The time decides first, as a number.
    assert!(run_stamp("solving-9-5-5", "solving") < run_stamp("solving-10-1-1", "solving"));
}
