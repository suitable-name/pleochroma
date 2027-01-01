//! What a tool's answer asks the view to show.

use super::{ToolHover, look_of};
use std::cell::Cell;

#[test]
fn a_tools_answer_decides_what_the_pointer_shows() {
    let calls = Cell::new(0_u32);
    let below = || {
        calls.set(calls.get() + 1);
        "below".to_string()
    };
    let only_hint = |text: &'static str| format!("hint {text}");

    assert_eq!(look_of(&ToolHover::Dragging, only_hint, below), None);
    assert_eq!(calls.get(), 0);

    assert_eq!(
        look_of(&ToolHover::Hint("turn"), only_hint, below),
        Some("hint turn".to_string())
    );
    assert_eq!(calls.get(), 0);

    assert_eq!(
        look_of(&ToolHover::Free, only_hint, below),
        Some("below".to_string())
    );
    assert_eq!(calls.get(), 1);
}
