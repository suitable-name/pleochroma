//! Request numbers that outlive a lighting session.

use std::cell::Cell;

#[derive(Clone, Copy, Default)]
pub(super) struct Numbers {
    pub(super) open_generation: u64,
    pub(super) env_decode: u64,
    pub(super) env_decode_at_open: u64,
    pub(super) openings: u64,
}

thread_local! {
    static NUMBERS: Cell<Numbers> = const { Cell::new(Numbers {
        open_generation: 0,
        env_decode: 0,
        env_decode_at_open: 0,
        openings: 0,
    }) };
}

pub(super) fn read() -> Numbers {
    NUMBERS.get()
}

pub(super) fn change<R>(f: impl FnOnce(&mut Numbers) -> R) -> R {
    let mut numbers = read();
    let result = f(&mut numbers);
    NUMBERS.set(numbers);
    result
}

pub(super) fn move_on() {
    change(|numbers| {
        numbers.open_generation = numbers.open_generation.wrapping_add(1);
        numbers.env_decode = numbers.env_decode.wrapping_add(1);
        numbers.env_decode_at_open = numbers.env_decode;
        numbers.openings = numbers.openings.wrapping_add(1);
    });
}
