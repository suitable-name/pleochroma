//! Small helpers that several test files share.

use pleochroma_cut_ui_units::{
    AccessibleRole, PhysicscolorModel, click, find, keys, pump, type_text,
};
use slint::ComponentHandle;

/// The color written `#rrggbb`, else `None`.
fn parse_hex(text: &str) -> Option<slint::Color> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let [_, red, green, blue] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some(slint::Color::from_rgb_u8(red, green, blue))
}

/// Answers the three callbacks of a color picker's hex field as the app does.
pub fn answer_hex(model: &PhysicscolorModel<'_>) {
    model.on_format_hex(|color| {
        format!(
            "#{:02x}{:02x}{:02x}",
            color.red(),
            color.green(),
            color.blue()
        )
        .into()
    });
    model.on_parse_hex(|text, fallback| parse_hex(&text).unwrap_or(fallback));
    model.on_hex_state(|text| i32::from(parse_hex(&text).is_none()));
}

/// Picks in the list called `label`: opens it, moves the choice by `steps` (down is positive),
/// closes it.
pub fn pick<C: ComponentHandle>(ui: &C, label: &str, steps: i32) {
    click(&find(ui, AccessibleRole::Combobox, label));
    for _ in 0..steps.abs() {
        keys(ui, if steps > 0 { "Down" } else { "Up" });
    }
    keys(ui, "Return");
    pump(600);
}

/// Picks the entry called `entry` with the pointer, as a cutter who opens the list and clicks:
/// also the entry that is chosen already.
pub fn pick_entry<C: ComponentHandle>(ui: &C, label: &str, entry: &str) {
    click(&find(ui, AccessibleRole::Combobox, label));
    pump(600);
    click(&find(ui, AccessibleRole::ListItem, entry));
    pump(600);
}

/// Types `text` over everything the text field called `field` holds.
pub fn overwrite<C: ComponentHandle>(ui: &C, field: &str, text: &str) {
    click(&find(ui, AccessibleRole::TextInput, field));
    keys(ui, "Ctrl+A");
    type_text(ui, text);
    pump(600);
}
