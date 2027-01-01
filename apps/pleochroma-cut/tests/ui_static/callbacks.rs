//! Which handler serves the callback of a window.

use super::{RustHandlers, callback_findings, handler, read_text, window_types};

#[test]
fn a_handler_of_another_model_does_not_serve_a_window() {
    let files = |source: &str| vec![read_text("sample.slint", source)];
    let window = files("export component SampleWindow inherits Window { callback mode_changed(); }");
    for (windows, served) in [
        (&[][..], false),
        (&["OtherWindow"][..], false),
        (&["SampleWindow"][..], true),
        (&["OtherWindow", "SampleWindow"][..], true),
    ] {
        let rust: RustHandlers = [handler(None, "on_mode_changed", windows)].into();
        let findings = callback_findings(&window, &rust);
        assert_eq!(findings.is_empty(), served, "{windows:?}: {findings:?}");
    }

    let others = files(
        "export global SampleModel { callback mode_changed(); }\n\
         export component SamplePart inherits Rectangle { callback mode_changed(); }\n",
    );
    let rust: RustHandlers = [handler(None, "on_mode_changed", &[])].into();
    assert_eq!(callback_findings(&others, &rust), [] as [String; 0]);

    let named = window_types(
        "use crate::{MainWindow, SampleWindow}; let window_x = 1; struct Windowed;",
    );
    assert_eq!(
        named.into_iter().collect::<Vec<_>>(),
        ["MainWindow", "SampleWindow"]
    );
}
