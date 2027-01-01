//! What a canceled drag of a handle must leave behind.

/// Two places closer than this in x and y are the same.
const SAME_PLACE: f32 = 1e-4;

fn same(first: (f32, f32), second: (f32, f32)) -> bool {
    (first.0 - second.0).abs() < SAME_PLACE && (first.1 - second.1).abs() < SAME_PLACE
}

/// What is wrong with a drag that was canceled, as check name and sentence: the handle must stay
/// where the drag left it, also when the pointer moves on.
#[must_use]
pub fn problem(
    dragged: Option<(f32, f32)>,
    after_cancel: Option<(f32, f32)>,
    later: Option<(f32, f32)>,
) -> Option<(&'static str, String)> {
    let kept = dragged
        .zip(after_cancel)
        .is_some_and(|(before, after)| same(before, after));
    if !kept {
        return Some((
            "pattern-pointer-cancel-keeps",
            format!("the cancel moved the handle: {dragged:?} -> {after_cancel:?}"),
        ));
    }
    let stayed = after_cancel
        .zip(later)
        .is_some_and(|(before, after)| same(before, after));
    (!stayed).then(|| {
        (
            "pattern-pointer-cancel",
            format!("a move after a canceled drag moved the handle: {after_cancel:?} -> {later:?}"),
        )
    })
}

#[cfg(test)]
mod tests;
