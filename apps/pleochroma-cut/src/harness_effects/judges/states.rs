//! Whether a state of a click pass was reached, told from what its caller sees.

/// Runs `steps`; what is called `mark` must not show before them and shows after `wait`.
///
/// # Errors
///
/// The mark shows before the steps, or the error of the steps or of the wait.
pub fn to_mark(
    mark: &str,
    shows: impl Fn() -> bool,
    steps: impl FnOnce() -> Result<(), String>,
    wait: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if shows() {
        return Err(format!(
            "its mark {mark:?} shows before the state is opened, so it proves nothing"
        ));
    }
    steps()?;
    wait()
}

/// Waits for the effect of a press and ends its credit with the answer.
///
/// # Errors
///
/// The error of the press, after which nothing is waited for, or of the wait.
pub fn press_ends<C>(
    press: Result<C, String>,
    wait: impl FnOnce() -> Result<(), String>,
    end: impl FnOnce(C, bool),
) -> Result<(), String> {
    let credit = press?;
    let reached = wait();
    end(credit, reached.is_ok());
    reached
}

/// `list` (positions with commas) with the entry `from` replaced by `to`; `None` when it has no
/// such entry.
#[must_use]
pub fn replaced_entry(list: &str, from: &str, to: &str) -> Option<String> {
    let mut found = false;
    let entries: Vec<&str> = list
        .split(',')
        .map(str::trim)
        .map(|entry| {
            if entry == from {
                found = true;
                to
            } else {
                entry
            }
        })
        .collect();
    found.then(|| entries.join(", "))
}

/// The place in `rows` (id and title) of the first design beside the open one.
///
/// The open one is told by the `selected` id and by `open_title`; a row that shares either is
/// passed over.
///
/// # Errors
///
/// The list holds no such row.
pub fn other_entry(
    rows: &[(i32, String)],
    selected: i32,
    open_title: &str,
) -> Result<usize, String> {
    rows.iter()
        .position(|(id, title)| *id != selected && title != open_title)
        .ok_or_else(|| {
            format!(
                "the library lists {} designs and none beside the open one, although two or \
                 more were seeded",
                rows.len()
            )
        })
}

/// The place in `names` of the first of `wanted` that a name contains, in any letter case.
#[must_use]
pub fn first_listed(names: &[String], wanted: &[&str]) -> Option<usize> {
    let names: Vec<String> = names.iter().map(|name| name.to_lowercase()).collect();
    wanted.iter().find_map(|wanted| {
        let wanted = wanted.to_lowercase();
        names.iter().position(|name| name.contains(&wanted))
    })
}

#[cfg(test)]
mod tests;
