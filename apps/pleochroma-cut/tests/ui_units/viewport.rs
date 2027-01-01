//! Tests of the picture of the design viewport and of the cards on it.

mod axis;
mod overlays;
mod photo;
mod picture_cards;
mod solid;
mod solid_pointer;
mod tilt_chart;

use pleochroma_cut_ui_units::{
    EditorModel, SolidPreviewModel, SolidViewportUnit, ViewportModel, pump,
};
use slint::{
    ComponentHandle as _, LogicalPosition, SharedString,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::cell::Cell;

thread_local! {
    /// Where the last `Pointer::to` of this test's thread put the pointer.
    static AT: Cell<(f32, f32)> = const { Cell::new((0.0, 0.0)) };
}

/// Where the pointer is.
fn at() -> LogicalPosition {
    let (x, y) = AT.get();
    LogicalPosition::new(x, y)
}

/// Runs `body` while `key` is held down.
pub fn holding(ui: &SolidViewportUnit, key: Key, body: impl FnOnce()) {
    let text = SharedString::from(key);
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    body();
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
    pump(0);
}

/// The pointer over the picture. Each call sends one real window event and then `pump(0)`.
pub struct Pointer<'a> {
    ui: &'a SolidViewportUnit,
}

impl Pointer<'_> {
    pub fn to(&self, x: f32, y: f32) {
        AT.set((x, y));
        let position = LogicalPosition::new(x, y);
        self.ui
            .window()
            .dispatch_event(WindowEvent::PointerMoved { position });
        pump(0);
    }

    pub fn leave(&self) {
        self.ui.window().dispatch_event(WindowEvent::PointerExited);
        pump(0);
    }

    /// Presses `button` where the pointer is.
    pub fn down(&self, button: PointerEventButton) {
        let position = at();
        self.ui
            .window()
            .dispatch_event(WindowEvent::PointerPressed { position, button });
        pump(0);
    }

    /// Releases `button` where the pointer is.
    pub fn up(&self, button: PointerEventButton) {
        let position = at();
        self.ui
            .window()
            .dispatch_event(WindowEvent::PointerReleased { position, button });
        pump(0);
    }

    /// Turns the wheel by `delta_y` logical pixels where the pointer is.
    pub fn turn(&self, delta_y: f32) {
        let position = at();
        self.ui
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y,
            });
        pump(0);
    }
}

/// The picture of the editor's own design in view mode `mode`, with the pointer outside.
pub fn picture(mode: i32) -> SolidViewportUnit {
    let ui = SolidViewportUnit::new().expect("the unit is built");
    let viewport = ui.global::<ViewportModel>();
    viewport.set_view_owner(1);
    viewport.set_gestures_seen(true);
    ui.global::<EditorModel>().set_has_design(true);
    ui.global::<SolidPreviewModel>().set_view_mode(mode);
    pump(0);
    ui
}
