//! Exact comparison of a stored Design Paths reference and a fresh run.

/// Allows CRLF line endings; every other byte belongs to the reference.
pub(super) fn exact(stored: &str, fresh: &str) -> Result<(), String> {
    let stored = stored.replace("\r\n", "\n");
    let fresh = fresh.replace("\r\n", "\n");
    let mut expected = stored.split_inclusive('\n');
    let mut actual = fresh.split_inclusive('\n');
    let mut line = 0;
    loop {
        line += 1;
        match (expected.next(), actual.next()) {
            (Some(wanted), Some(found)) if wanted == found => {}
            (Some(wanted), Some(found)) => {
                let show_end = |text: &str| if text.ends_with('\n') { "" } else { " (no newline)" };
                return Err(format!(
                    "line {line} differs:\n  golden: {}{}\n  fresh:  {}{}",
                    wanted.strip_suffix('\n').unwrap_or(wanted),
                    show_end(wanted),
                    found.strip_suffix('\n').unwrap_or(found),
                    show_end(found),
                ));
            }
            (Some(wanted), None) => {
                return Err(format!("line {line} is missing: {}", wanted.strip_suffix('\n').unwrap_or(wanted)));
            }
            (None, Some(found)) => {
                return Err(format!("line {line} is extra: {}", found.strip_suffix('\n').unwrap_or(found)));
            }
            (None, None) => return Ok(()),
        }
    }
}

/// Uses the same reader as the six live pins, on a complete real fixture and on its mutations.
#[test]
fn the_paths_reference_rejects_a_changed_figure_and_incomplete_data() {
    const PIN: &str = include_str!("../fixtures/round_brilliant.golden.txt");
    const FIGURE: &str = "base.figure.table_up.brilliance_pct: 56.917";
    const CHANGED: &str = "base.figure.table_up.brilliance_pct: 57.917";

    let canonical = PIN.replace("\r\n", "\n");
    let pin = canonical.as_str();
    assert_eq!(pin.lines().nth(11), Some(FIGURE));
    assert_eq!(exact(pin, pin), Ok(()));
    assert_eq!(exact(&pin.replace('\n', "\r\n"), pin), Ok(()));
    assert_eq!(
        exact(pin, &pin.replacen(FIGURE, CHANGED, 1)),
        Err(format!("line 12 differs:\n  golden: {FIGURE}\n  fresh:  {CHANGED}"))
    );
    let dropped = pin.replacen(&format!("{FIGURE}\n"), "", 1);
    assert_eq!(
        exact(pin, &dropped),
        Err(format!(
            "line 12 differs:\n  golden: {FIGURE}\n  fresh:  base.figure.table_up.fire_index: 43.828"
        ))
    );

    let mut records = pin.lines();
    let last = records.next_back().expect("the fixture ends with a complete record");
    let end = records.count() + 1;
    let without_last = pin.strip_suffix(&format!("{last}\n")).expect("the fixture ends with LF");
    assert_eq!(exact(pin, without_last), Err(format!("line {end} is missing: {last}")));
    assert_eq!(
        exact(pin, &format!("{pin}extra: 1\n")),
        Err(format!("line {} is extra: extra: 1", end + 1))
    );
    assert_eq!(
        exact(pin, pin.strip_suffix('\n').expect("the fixture ends with LF")),
        Err(format!("line {end} differs:\n  golden: {last}\n  fresh:  {last} (no newline)"))
    );
    let extra_space = format!("{FIGURE} ");
    assert_eq!(
        exact(pin, &pin.replacen(FIGURE, &extra_space, 1)),
        Err(format!("line 12 differs:\n  golden: {FIGURE}\n  fresh:  {extra_space}"))
    );
}
