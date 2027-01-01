//! What the detail pages of the shown run have had traced, and which parts a worker was asked for.
//! Beside `state` (800-line limit); pure, no window and no thread.

use super::detail::MAP_EDGE;
use crate::bridge::pixel_buffer::rgba_image;
use pleochroma::{
    color::metrics::{PatternStack, TiltWindow},
    renderer::{PatternLayer, pattern_map_rgba},
};
use pleochroma_editor::explore_view::SheetChangeRowView;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// The two rock maps of one stone, painted for both palettes: Static When Rocked, Viewer's
/// Reflection.
#[derive(Debug, Clone)]
pub(super) struct MapPair {
    normal: [SharedPixelBuffer<Rgba8Pixel>; 2],
    high_contrast: [SharedPixelBuffer<Rgba8Pixel>; 2],
}

impl MapPair {
    /// Paints both layers of `stack` in both palettes; `None` when a map comes out empty.
    #[must_use]
    pub(super) fn paint(stack: &PatternStack) -> Option<Self> {
        let edge = usize::try_from(MAP_EDGE).ok()?;
        let map = |layer, high_contrast| {
            let rgba = pattern_map_rgba(stack, layer, MAP_EDGE, high_contrast);
            (rgba.len() == edge * edge * 4).then(|| {
                SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, MAP_EDGE, MAP_EDGE)
            })
        };
        let pair = |high_contrast| {
            Some([
                map(PatternLayer::StaticWhenRocked, high_contrast)?,
                map(PatternLayer::ViewerReflection, high_contrast)?,
            ])
        };
        Some(Self {
            normal: pair(false)?,
            high_contrast: pair(true)?,
        })
    }

    /// The two maps in the palette asked for; no pixel is copied.
    #[must_use]
    pub(super) fn images(&self, high_contrast: bool) -> [Image; 2] {
        let buffers = if high_contrast {
            &self.high_contrast
        } else {
            &self.normal
        };
        [
            rgba_image(buffers[0].clone()),
            rgba_image(buffers[1].clone()),
        ]
    }

    /// Maps of one value in every byte, for the tests that need no trace.
    #[cfg(test)]
    #[must_use]
    pub(super) fn flat(byte: u8) -> Self {
        let buffer = |byte: u8| {
            let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(MAP_EDGE, MAP_EDGE);
            buffer
                .make_mut_slice()
                .fill(Rgba8Pixel::new(byte, byte, byte, byte));
            buffer
        };
        Self {
            normal: [buffer(byte), buffer(byte / 2 + 1)],
            high_contrast: [buffer(byte), buffer(byte / 2 + 1)],
        }
    }
}

/// What the page of one path needs from the worker now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    /// Nothing is missing.
    Idle,
    /// The running job is the right one.
    Keep,
    /// Ask for these parts.
    Ask(Asks),
}

/// What the detail page needed a worker for, for one path.
#[derive(Debug, Clone, Default)]
pub(super) struct PathExtra {
    /// The rows of "What changes on the sheet".
    pub sheet: Vec<SheetChangeRowView>,
    /// The path's maps, 256 px.
    pub maps: Option<MapPair>,
    /// The path's tilt profile traced to 90 degrees, when the display range needed it.
    pub wide: Option<Arc<TiltWindow>>,
}

/// What the detail pages of the shown run have had traced, kept for the session of the result.
#[derive(Debug, Default)]
pub(super) struct DetailCache {
    /// The id of the run these belong to.
    pub run_id: u64,
    /// The base design's two maps, once.
    pub base_maps: Option<MapPair>,
    /// The base design's tilt profile to 90 degrees, once.
    pub base_wide: Option<Arc<TiltWindow>>,
    /// The paths', by path id.
    pub paths: BTreeMap<u32, PathExtra>,
    /// The path ids a worker was asked the sheet and the maps for.
    pub asked: BTreeSet<u32>,
    /// The path ids a worker was asked the wide tilt profile for (a page
    /// first shown at a narrow display range asks again when the range is widened).
    pub asked_wide: BTreeSet<u32>,
    /// The parts of the base design asked for ([`Asks::BASE_MAPS`], [`Asks::BASE_WIDE`]).
    pub asked_base: u8,
    /// The path ids whose wide tilt profile was asked for and did not come back.
    lost_wide: BTreeSet<u32>,
    /// The base design's wide tilt profile was asked for and did not come back.
    lost_base_wide: bool,
    /// The sentence per path whose sheet or maps did not come.
    lost: BTreeMap<u32, String>,
    /// The same for the maps of the base design, which every page shows; empty when they came.
    lost_base: String,
    /// The path and the parts of the job that is on its way.
    in_flight: Option<(u32, Asks)>,
    /// Every ask made, in order (read by the UI harness).
    #[cfg(feature = "ui-harness")]
    pub asks_log: Vec<Asks>,
}

/// The parts of a detail page a worker is asked for, as bit flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Asks(u8);

impl Asks {
    /// The path's sheet rows and maps.
    pub(super) const PATH: u8 = 1;
    /// The path's wide tilt profile.
    pub(super) const PATH_WIDE: u8 = 2;
    /// The base design's maps.
    pub(super) const BASE_MAPS: u8 = 4;
    /// The base design's wide tilt profile.
    pub(super) const BASE_WIDE: u8 = 8;

    /// Whether `part` is asked for.
    #[must_use]
    pub(super) const fn has(self, part: u8) -> bool {
        self.0 & part != 0
    }

    /// Whether nothing is asked for.
    #[must_use]
    pub(super) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The asked parts that did not come back: `got` holds the parts that did.
    #[must_use]
    pub(super) const fn missing(self, got: u8) -> Self {
        Self(self.0 & !got)
    }

    /// This with `part` added.
    #[must_use]
    pub(super) const fn with(self, part: u8) -> Self {
        Self(self.0 | part)
    }

    /// No part.
    #[must_use]
    pub(super) const fn none() -> Self {
        Self(0)
    }
}

impl DetailCache {
    /// An empty cache for the run `run_id`.
    #[must_use]
    pub(super) const fn for_run(run_id: u64) -> Self {
        Self {
            run_id,
            base_maps: None,
            base_wide: None,
            paths: BTreeMap::new(),
            asked: BTreeSet::new(),
            asked_wide: BTreeSet::new(),
            asked_base: 0,
            lost_wide: BTreeSet::new(),
            lost_base_wide: false,
            lost: BTreeMap::new(),
            lost_base: String::new(),
            in_flight: None,
            #[cfg(feature = "ui-harness")]
            asks_log: Vec::new(),
        }
    }

    /// What the page of path `path_id` still needs, and marks it as asked.
    /// Every part is tracked on its own: a part that was not asked for before
    /// is asked now, whatever else was asked.
    pub(super) fn plan(&mut self, path_id: u32, display_wide: bool) -> Asks {
        let mut asks = Asks::none();
        if self.asked.insert(path_id) {
            asks = asks.with(Asks::PATH);
            self.lost.remove(&path_id);
        }
        if display_wide && self.asked_wide.insert(path_id) {
            asks = asks.with(Asks::PATH_WIDE);
            self.lost_wide.remove(&path_id);
        }
        if self.base_maps.is_none() && self.asked_base & Asks::BASE_MAPS == 0 {
            self.asked_base |= Asks::BASE_MAPS;
            asks = asks.with(Asks::BASE_MAPS);
            self.lost_base.clear();
        }
        if display_wide && self.base_wide.is_none() && self.asked_base & Asks::BASE_WIDE == 0 {
            self.asked_base |= Asks::BASE_WIDE;
            asks = asks.with(Asks::BASE_WIDE);
            self.lost_base_wide = false;
        }
        asks
    }

    /// What the page of `path_id` needs from the worker now. The marks of what was in flight
    /// are taken back first, so a job that is replaced leaves nothing marked that it did not
    /// deliver.
    pub(super) fn next(&mut self, path_id: u32, display_wide: bool) -> Next {
        let before = self.in_flight.take();
        if let Some((path, asks)) = before {
            self.unmark(path, asks);
        }
        let asks = self.plan(path_id, display_wide);
        if asks.is_empty() {
            return Next::Idle;
        }
        self.in_flight = Some((path_id, asks));
        if before == Some((path_id, asks)) {
            return Next::Keep;
        }
        #[cfg(feature = "ui-harness")]
        self.asks_log.push(asks);
        Next::Ask(asks)
    }

    /// `part` of the job for `path_id` is there now.
    pub(super) fn arrived(&mut self, path_id: u32, part: u8) {
        if part == Asks::PATH {
            self.asked.insert(path_id);
        }
        if part == Asks::PATH_WIDE {
            self.asked_wide.insert(path_id);
        }
        self.asked_base |= part & (Asks::BASE_MAPS | Asks::BASE_WIDE);
        self.out_of_flight(path_id, part);
    }

    /// What is on its way for the page of `path_id`.
    #[must_use]
    pub(super) const fn waiting_for(&self, path_id: u32) -> Asks {
        match self.in_flight {
            Some((path, asks)) if path == path_id => asks,
            _ => Asks::none(),
        }
    }

    /// Takes `parts` out of the job in flight, when it is the one of `path_id`.
    fn out_of_flight(&mut self, path_id: u32, parts: u8) {
        if let Some((path, asks)) = self.in_flight
            && path == path_id
        {
            let left = asks.missing(parts);
            self.in_flight = (!left.is_empty()).then_some((path, left));
        }
    }

    /// Removes the marks of `asks` without calling anything lost.
    fn unmark(&mut self, path_id: u32, asks: Asks) {
        if asks.has(Asks::PATH) {
            self.asked.remove(&path_id);
        }
        if asks.has(Asks::PATH_WIDE) {
            self.asked_wide.remove(&path_id);
        }
        self.asked_base &= !(asks.0 & (Asks::BASE_MAPS | Asks::BASE_WIDE));
    }

    /// A job of run `run_id` for path `path_id` that did not deliver `asks` (a failed spawn, a
    /// panic or a part that is missing): its marks go, so the next fill asks again, and `why` is
    /// kept for the parts that leave the page's frames empty. `false` when the run is no longer
    /// shown.
    pub(super) fn lose(&mut self, run_id: u64, path_id: u32, asks: Asks, why: &str) -> bool {
        let shown = self.run_id == run_id;
        if shown {
            self.out_of_flight(path_id, asks.0);
            self.forget(path_id, asks);
            if asks.has(Asks::PATH) {
                self.lost.insert(path_id, why.to_owned());
            }
            if asks.has(Asks::BASE_MAPS) {
                why.clone_into(&mut self.lost_base);
            }
        }
        shown
    }

    /// The sentence for what the page of `path_id` did not get, empty when nothing is missing.
    #[must_use]
    pub(super) fn lost_note(&self, path_id: u32) -> &str {
        self.lost
            .get(&path_id)
            .map_or(self.lost_base.as_str(), String::as_str)
    }

    /// Whether a wide tilt profile the page of `path_id` needs was lost and not asked again.
    #[must_use]
    pub(super) fn wide_lost(&self, path_id: u32) -> bool {
        self.lost_wide.contains(&path_id) || (self.base_wide.is_none() && self.lost_base_wide)
    }

    /// Takes back the marks of `failed` parts, so the next time the page is filled asks again.
    pub(super) fn forget(&mut self, path_id: u32, failed: Asks) {
        if failed.has(Asks::PATH) {
            self.asked.remove(&path_id);
        }
        if failed.has(Asks::PATH_WIDE) {
            self.asked_wide.remove(&path_id);
            self.lost_wide.insert(path_id);
        }
        if failed.has(Asks::BASE_WIDE) {
            self.lost_base_wide = true;
        }
        self.asked_base &= !(failed.0 & (Asks::BASE_MAPS | Asks::BASE_WIDE));
    }
}
