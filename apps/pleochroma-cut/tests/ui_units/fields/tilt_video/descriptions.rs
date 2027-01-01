//! What each widget of the tilt video section says about itself.

use super::full_section;
use pleochroma_cut_ui_units::{AccessibleRole, find, on_ui_thread};

#[test]
fn the_controls_of_the_tilt_section_describe_themselves() {
    on_ui_thread(|| {
        let ui = full_section();
        for (role, label, said) in [
            (
                AccessibleRole::Spinbox,
                "Start Angle in Degrees",
                "The tilt of the first frame, in whole degrees. 0 is table up, 90 is edge-on.",
            ),
            (
                AccessibleRole::Spinbox,
                "End Angle in Degrees",
                "The tilt of the last frame, in whole degrees.",
            ),
            (
                AccessibleRole::Spinbox,
                "Video Width in Pixels",
                "The width of the video in pixels, 128 to 8192. An odd number is made even.",
            ),
            (
                AccessibleRole::Spinbox,
                "Video Height in Pixels",
                "The height of the video in pixels, 128 to 8192. An odd number is made even.",
            ),
            (
                AccessibleRole::Combobox,
                "Video Resolution",
                "The size of the video in pixels. Custom lets you type your own.",
            ),
            (
                AccessibleRole::Slider,
                "Samples per Pixel, as a Power of Two",
                "How many light paths are traced for each pixel of each frame. Every step to the \
                 right doubles them, and with them the time.",
            ),
            (
                AccessibleRole::TextInput,
                "Video Folder Name Template",
                "The name of the folder the video is saved in. The words in braces below are \
                 replaced by the values of the video.",
            ),
            (
                AccessibleRole::Checkbox,
                "Include Optical Diagnostics (4 Samples/Pixel)",
                "Adds the optical diagnostics and a model caption to every frame of the video.",
            ),
        ] {
            let found = find(&ui, role, label).accessible_description();
            assert_eq!(found.as_deref(), Some(said), "{label}");
        }
    });
}
