//! Preference rules every front end shares: the interface scale choices with the combo
//! labels and index mapping, and the Larger Handles scale of the Solid view's drag handles.

#[cfg(test)]
mod tests;

/// How much larger the Solid viewport's handles are drawn (and grabbed) with the "Larger
/// Handles" preference: markers, strokes and the hit radius all scale by this.
pub const LARGE_HANDLE_SCALE: f32 = 1.6;

/// The handle scale for the "Larger Handles" preference: [`LARGE_HANDLE_SCALE`] when it is on,
/// `1.0` when it is off.
///
/// Front ends write it to the manipulation model's handle scale and multiply the hit radius
/// by the same factor.
#[must_use]
pub const fn handle_scale(large_handles: bool) -> f32 {
    if large_handles {
        LARGE_HANDLE_SCALE
    } else {
        1.0
    }
}

/// The UI scale percentages the Preferences dialog offers, besides `0` (Automatic: follow
/// the device's own scale).
pub const UI_SCALE_CHOICES: [u16; 8] = [75, 90, 100, 110, 125, 150, 175, 200];

/// The scale combo's first entry: Automatic.
pub const AUTOMATIC_LABEL: &str = "Automatic";

/// The labels of the scale combo: "Automatic", then one per [`UI_SCALE_CHOICES`] entry
/// ("75 %", ...), in that order.
#[must_use]
pub fn ui_scale_labels() -> Vec<String> {
    std::iter::once(AUTOMATIC_LABEL.to_owned())
        .chain(
            UI_SCALE_CHOICES
                .iter()
                .map(|percent| format!("{percent} %")),
        )
        .collect()
}

/// Whether `percent` is a value the setting may hold: `0` (Automatic) or one of
/// [`UI_SCALE_CHOICES`].
#[must_use]
pub const fn is_allowed_ui_scale_percent(percent: u16) -> bool {
    if percent == 0 {
        return true;
    }
    let mut index = 0;
    while index < UI_SCALE_CHOICES.len() {
        if UI_SCALE_CHOICES[index] == percent {
            return true;
        }
        index += 1;
    }
    false
}

/// `raw` as a stored scale: itself when allowed, else `0` (Automatic). The one rule a
/// loaded, hand-edited or dialog-chosen value passes through.
#[must_use]
pub fn normalize_ui_scale_percent(raw: i64) -> u16 {
    u16::try_from(raw)
        .ok()
        .filter(|percent| is_allowed_ui_scale_percent(*percent))
        .unwrap_or(0)
}

/// The percentage combo entry `index` stands for: `0` (Automatic) for the first entry and
/// for anything out of range.
#[must_use]
pub fn ui_scale_percent_for_index(index: i32) -> u16 {
    usize::try_from(index)
        .ok()
        .and_then(|entry| entry.checked_sub(1))
        .and_then(|choice| UI_SCALE_CHOICES.get(choice))
        .copied()
        .unwrap_or(0)
}

/// The combo entry for a stored `percent`: the entry of that percentage, else Automatic.
#[must_use]
pub fn ui_scale_index_for_percent(percent: u16) -> i32 {
    UI_SCALE_CHOICES
        .iter()
        .position(|&choice| choice == percent)
        .and_then(|choice| i32::try_from(choice + 1).ok())
        .unwrap_or(0)
}
