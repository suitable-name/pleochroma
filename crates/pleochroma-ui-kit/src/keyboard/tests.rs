use super::{Held, Holder, kind_of};

#[test]
fn what_holds_the_keyboard_follows_from_the_focused_item() {
    let input = |read_only, single_line| {
        Some(Held::Input {
            read_only,
            single_line,
        })
    };
    let cases = [
        (None, false, Holder::Nothing),
        (None, true, Holder::Popup),
        (Some(Held::Control), false, Holder::Control),
        (Some(Held::Control), true, Holder::Control),
        (input(false, true), false, Holder::Line),
        (input(false, false), false, Holder::Text),
        (input(true, true), false, Holder::Control),
        (input(true, false), false, Holder::Control),
    ];
    for (held, menu_open, expected) in cases {
        assert_eq!(kind_of(held, menu_open), expected);
    }
}
