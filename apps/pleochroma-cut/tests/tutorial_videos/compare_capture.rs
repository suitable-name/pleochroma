//! Film the actual Compare pop-out as a second captured window.

use crate::{
    debug_log,
    director::Film,
    held_pointer, pacing,
    pixel_signature::{Cached, Signature},
    support::{WindowView, app::pump},
    targets,
};
use pleochroma_cut::{
    CompareModel, CompareWindow, RetargetModel,
    harness_support::{self, SecondaryWindow},
};
use slint::{
    ComponentHandle, Image, LogicalPosition, Rgba8Pixel, SharedPixelBuffer,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;

type RgbaBuffer = SharedPixelBuffer<Rgba8Pixel>;

#[derive(Clone, PartialEq, Eq)]
struct ComparePixels {
    before_size: (u32, u32),
    after_size: (u32, u32),
    before: Vec<u8>,
    after: Vec<u8>,
}

impl ComparePixels {
    fn both_differ_from(&self, other: &Self) -> bool {
        (self.before_size != other.before_size || self.before != other.before)
            && (self.after_size != other.after_size || self.after != other.after)
    }

    fn signature(&self) -> Signature {
        Signature::of(self.before_size, &self.before, self.after_size, &self.after)
    }
}

impl Film<'_> {
    /// Puts the Compare window the shared route just opened into the recording.
    pub(crate) fn attach_compare_window(&mut self) -> Result<(), String> {
        self.attach_window(SecondaryWindow::Compare)?;
        let compare = harness_support::compare_window().ok_or("Compare window disappeared")?;
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            let model = compare.global::<CompareModel>();
            !model.get_before_label().is_empty()
                && !model.get_after_label().is_empty()
                && model.get_before_image().size().width > 0
                && model.get_after_image().size().width > 0
        }) {
            return Err("Compare window did not render both labelled images".into());
        }
        self.rec.chapter("Compare to Baseline");
        self.rec
            .caption("Compare the two designs in the separate window.");
        self.rec.hold(pacing::RESULT_HOLD)?;
        Ok(())
    }

    pub(crate) fn film_compare_read_close(&mut self) -> Result<(), String> {
        let compare = harness_support::compare_window()
            .ok_or("Compare window is missing on its reading step")?;
        let origin = self.drawn(Some(SecondaryWindow::Compare))?.origin;
        if !compare.global::<CompareModel>().get_is_open() {
            return Err("Compare window has no live comparison".into());
        }
        self.compare_pick_controls(&compare)?;
        self.compare_drag_divider(&compare)?;
        self.compare_orbit_zoom_reset(&compare, origin)?;
        self.compare_close(&compare)
    }

    /// Clicks each mode and each renderer control of the Compare window and reads the choice back.
    fn compare_pick_controls(&mut self, compare: &CompareWindow) -> Result<(), String> {
        let model = compare.global::<CompareModel>();
        for (label, index) in [("Overlay", 2), ("Split Slider", 1), ("Side by Side", 0)] {
            let view = WindowView::of("CompareWindow", compare);
            let spot = targets::run_label(&view, label)
                .ok_or_else(|| format!("Compare window control {label:?} is missing"))?;
            self.click_in_window(SecondaryWindow::Compare, &spot)?;
            if model.get_mode_index() != index {
                return Err(format!(
                    "Compare {label:?} click did not select mode {index}"
                ));
            }
            self.rec.hold(Duration::from_millis(450))?;
        }
        for (label, index) in [("Path-Traced", 1), ("Ray-Traced", 2), ("Solid", 0)] {
            let spot = targets::run_label(&WindowView::of("CompareWindow", compare), label)
                .ok_or_else(|| format!("Compare renderer control {label:?} is missing"))?;
            self.click_in_window(SecondaryWindow::Compare, &spot)?;
            if model.get_renderer_index() != index {
                return Err(format!("Compare renderer {label:?} did not select {index}"));
            }
            self.rec.hold(Duration::from_millis(600))?;
        }
        Ok(())
    }

    /// Presses at `start`, drags to `end` and releases (both are window-local positions in the
    /// Compare window). The release is sent even when the drag fails, at the last point reached,
    /// and the drag's error is returned after it.
    fn compare_drag(&mut self, start: (f32, f32), end: (f32, f32)) -> Result<(), String> {
        let compare = harness_support::compare_window().ok_or("Compare window disappeared")?;
        let origin = self.drawn(Some(SecondaryWindow::Compare))?.origin;
        let frame_start = (origin.0 + start.0, origin.1 + start.1);
        if self.cursor != frame_start {
            self.glide_to(frame_start)?;
        }
        held_pointer::held(
            self,
            |_| {
                compare
                    .window()
                    .dispatch_event(WindowEvent::PointerPressed {
                        position: LogicalPosition::new(start.0, start.1),
                        button: PointerEventButton::Left,
                    });
                pump(30);
            },
            |film| film.drag_along(Some(SecondaryWindow::Compare), start, end),
            |film| {
                let at = film.cursor;
                compare
                    .window()
                    .dispatch_event(WindowEvent::PointerReleased {
                        position: LogicalPosition::new(at.0 - origin.0, at.1 - origin.1),
                        button: PointerEventButton::Left,
                    });
                pump(60);
            },
        )
    }

    /// Switches to the split view and drags its divider sideways.
    fn compare_drag_divider(&mut self, compare: &CompareWindow) -> Result<(), String> {
        let model = compare.global::<CompareModel>();
        let split = targets::run_label(&WindowView::of("CompareWindow", compare), "Split Slider")
            .ok_or("Compare Split Slider control is missing")?;
        self.click_in_window(SecondaryWindow::Compare, &split)?;
        let divider =
            targets::run_label(&WindowView::of("CompareWindow", compare), "Split Divider")
                .ok_or("Compare Split Divider is missing")?;
        let (x, y) = divider.center();
        let before = model.get_split_fraction();
        self.compare_drag((x, y), (x + 70.0, y))?;
        pump(60);
        if (model.get_split_fraction() - before).abs() < f32::EPSILON {
            return Err("Compare split divider drag did not change its position".into());
        }
        self.rec.hold(Duration::from_millis(450))
    }

    /// Captures the solid baseline, then demonstrates zoom, orbit and the real double-click reset.
    fn compare_orbit_zoom_reset(
        &mut self,
        compare: &CompareWindow,
        origin: (f32, f32),
    ) -> Result<(), String> {
        let picture = targets::run_label(
            &WindowView::of("CompareWindow", compare),
            "Comparison of the Two Stones",
        )
        .ok_or("Compare image area is missing")?;
        let model = compare.global::<CompareModel>();
        if model.get_renderer_index() != 0 {
            return Err(format!(
                "Compare must use Solid before pose readback, renderer={}",
                model.get_renderer_index()
            ));
        }
        let (x, y) = (
            picture.w.mul_add(0.25, picture.x),
            picture.h.mul_add(0.5, picture.y),
        );
        let (before_reset, after_reset) = self.double_click_compare(compare, origin, (x, y))?;
        let baseline = Self::wait_compare_generation_pixels(compare, &before_reset, &after_reset)?;
        self.rec
            .scroll_at_in(compare.window(), (x, y), origin, -120.0)?;
        let zoomed = Self::wait_compare_pixels(compare, Some(&baseline))?;
        if !zoomed.both_differ_from(&baseline) {
            return Err("Compare wheel zoom did not change both Solid images".into());
        }
        self.rec.hold(Duration::from_millis(450))?;

        self.compare_drag((x, y), (x + 52.0, y + 25.0))?;
        let orbited = Self::wait_compare_pixels(compare, Some(&zoomed))?;
        if !orbited.both_differ_from(&zoomed) {
            return Err("Compare orbit drag did not change both Solid images".into());
        }
        self.rec.hold(Duration::from_millis(450))?;
        self.double_click_compare(compare, origin, (x, y))?;
        let reset = Self::wait_compare_pixels_equal(compare, &baseline)?;
        if reset != baseline {
            return Err("Compare double-click did not restore the original Solid images".into());
        }
        self.rec.hold(Duration::from_millis(450))
    }

    /// Sends two pointer press/release pairs at one visible point, with no cursor movement
    /// between them; the click ripple appears after the second release.
    fn double_click_compare(
        &mut self,
        compare: &CompareWindow,
        origin: (f32, f32),
        point: (f32, f32),
    ) -> Result<(Image, Image), String> {
        let window = compare.window();
        self.glide_to((origin.0 + point.0, origin.1 + point.1))?;
        self.rec.hold(pacing::BEFORE_CLICK)?;
        let position = LogicalPosition::new(point.0, point.1);
        debug_log::pointer("click", window, point, origin, "double click");
        window.dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        window.dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        pump(20);
        self.rec.hold(Duration::from_millis(80))?;
        // Image handles are read after the first click, just before the second. The pair that
        // follows must be a new frame generation, which shows the reset ran.
        let model = compare.global::<CompareModel>();
        let before = model.get_before_image();
        let after = model.get_after_image();
        window.dispatch_event(WindowEvent::PointerPressed {
            position,
            button: PointerEventButton::Left,
        });
        window.dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
        pump(20);
        self.rec.click()?;
        pump(60);
        Ok((before, after))
    }

    fn wait_compare_pixels(
        compare: &CompareWindow,
        different_from: Option<&ComparePixels>,
    ) -> Result<ComparePixels, String> {
        let baseline = different_from.map(ComparePixels::signature);
        let mut previous: Option<Signature> = None;
        let mut cache = Cached::default();
        let mut stable_samples = 0;
        let ready = pacing::wait_real(pacing::STEP_TIMEOUT, || {
            let stamp = Self::compare_stamp(compare);
            let Ok(current) = cache.read(stamp, || Self::compare_signature(compare)) else {
                previous = None;
                stable_samples = 0;
                return false;
            };
            if baseline.is_some_and(|baseline| !current.both_differ_from(&baseline)) {
                previous = Some(current);
                stable_samples = 0;
                return false;
            }
            if previous == Some(current) {
                stable_samples += 1;
            } else {
                stable_samples = 0;
            }
            previous = Some(current);
            stable_samples >= 3
        });
        if !ready {
            return Err("Compare Solid images did not reach a stable pixel readback".into());
        }
        // The one copy of the pixels: the poll only compared signatures.
        Self::compare_pixels(compare)
    }

    fn wait_compare_generation_pixels(
        compare: &CompareWindow,
        previous_before: &Image,
        previous_after: &Image,
    ) -> Result<ComparePixels, String> {
        let model = compare.global::<CompareModel>();
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || {
            model.get_before_image() != *previous_before
                && model.get_after_image() != *previous_after
        }) {
            return Err(
                "Compare double-click did not produce a new paired image generation".into(),
            );
        }
        Self::wait_compare_pixels(compare, None)
    }

    fn wait_compare_pixels_equal(
        compare: &CompareWindow,
        expected: &ComparePixels,
    ) -> Result<ComparePixels, String> {
        let wanted = expected.signature();
        let mut cache = Cached::default();
        let mut stable_samples = 0;
        let ready = pacing::wait_real(pacing::STEP_TIMEOUT, || {
            let stamp = Self::compare_stamp(compare);
            let Ok(current) = cache.read(stamp, || Self::compare_signature(compare)) else {
                stable_samples = 0;
                return false;
            };
            if current == wanted {
                stable_samples += 1;
            } else {
                stable_samples = 0;
            }
            stable_samples >= 3
        });
        if !ready {
            return Err("Compare double-click did not restore both baseline images".into());
        }
        Self::compare_pixels(compare)
    }

    /// The readable RGBA buffers of both images.
    fn compare_buffers(compare: &CompareWindow) -> Result<(RgbaBuffer, RgbaBuffer), String> {
        let model = compare.global::<CompareModel>();
        let before = model
            .get_before_image()
            .to_rgba8()
            .ok_or("Compare before image has no readable RGBA pixels")?;
        let after = model
            .get_after_image()
            .to_rgba8()
            .ok_or("Compare after image has no readable RGBA pixels")?;
        if before.width() == 0 || before.height() == 0 || after.width() == 0 || after.height() == 0
        {
            return Err("Compare image pixel buffers are empty".into());
        }
        Ok((before, after))
    }

    /// The change stamp of a poll: the two image handles. An unchanged handle is an unchanged
    /// picture, so the pixels are converted only when a handle is new.
    fn compare_stamp(compare: &CompareWindow) -> (Image, Image) {
        let model = compare.global::<CompareModel>();
        (model.get_before_image(), model.get_after_image())
    }

    /// What a changed stamp reads: sizes and hashes, no pixel copy.
    fn compare_signature(compare: &CompareWindow) -> Result<Signature, String> {
        let (before, after) = Self::compare_buffers(compare)?;
        Ok(Signature::of(
            (before.width(), before.height()),
            before.as_bytes(),
            (after.width(), after.height()),
            after.as_bytes(),
        ))
    }

    fn compare_pixels(compare: &CompareWindow) -> Result<ComparePixels, String> {
        let (before, after) = Self::compare_buffers(compare)?;
        Ok(ComparePixels {
            before_size: (before.width(), before.height()),
            after_size: (after.width(), after.height()),
            before: before.as_bytes().to_vec(),
            after: after.as_bytes().to_vec(),
        })
    }

    /// Closes the Compare window, then the snapshot table behind it when that is still open.
    fn compare_close(&mut self, compare: &CompareWindow) -> Result<(), String> {
        let close = targets::run_label(&WindowView::of("CompareWindow", compare), "Close")
            .ok_or("Compare window Close button is missing")?;
        self.click_in_window(SecondaryWindow::Compare, &close)?;
        if harness_support::compare_window().is_some()
            || compare.global::<CompareModel>().get_is_open()
        {
            return Err("Compare Close click left the window open".into());
        }
        self.detach_window();
        let table = self.ui.global::<RetargetModel>();
        if table.get_compare_open() {
            let close = targets::run_label(&self.view(), "Close")
                .ok_or("snapshot comparison table Close button is missing")?;
            self.click_and_invoke(&close)?;
            if table.get_compare_open() {
                return Err("snapshot table Close click did not close it".into());
            }
        }
        self.rec.caption("");
        Ok(())
    }
}
