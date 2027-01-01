//! A separate Slint testing backend and stack for each test.

const STACK_BYTES: usize = 16 * 1024 * 1024;

/// Runs `body` on a new thread with a Slint testing backend of its own.
///
/// # Panics
///
/// Panics if the system gives no thread and propagates any panic from `body`.
pub fn on_ui_thread(body: impl FnOnce() + Send + 'static) {
    let name = std::thread::current().name().unwrap_or("ui-unit").to_owned();
    let test = std::thread::Builder::new()
        .name(name)
        .stack_size(STACK_BYTES)
        .spawn(move || {
            i_slint_backend_testing::init_no_event_loop();
            body();
        });
    if let Err(panic) = test.expect("a thread for the test").join() {
        std::panic::resume_unwind(panic);
    }
}
