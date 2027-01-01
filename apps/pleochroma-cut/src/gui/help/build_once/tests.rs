use super::BuildOnce;

/// Nothing is built until somebody asks (startup asks nobody), and
/// reading the cell never builds it.
#[test]
fn nothing_is_built_until_it_is_asked_for() {
    let cell = BuildOnce::<Vec<u8>>::new();
    assert_eq!(cell.builds(), 0);
    assert!(cell.get().is_none());
    assert_eq!(cell.builds(), 0, "a read does not build");
}

/// The first ask builds, every later ask reuses the value.
#[test]
fn the_first_ask_builds_once_and_later_asks_reuse_it() {
    let cell = BuildOnce::<Vec<u8>>::new();
    assert_eq!(cell.get_or_build(|| vec![1, 2, 3]), &[1, 2, 3]);
    assert_eq!(cell.get_or_build(|| vec![9]), &[1, 2, 3]);
    assert_eq!(cell.get(), Some(&vec![1, 2, 3]));
    assert_eq!(cell.builds(), 1);
}
