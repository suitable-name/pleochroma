//! The vertical pass of a design video, as text: what a recording logged becomes the two files
//! ffmpeg needs to turn the landscape master into a vertical video.
//!
//! The application is never laid out for a vertical window. The master is the usual recording of
//! the 1920 x 1080 window, and the vertical video is that picture seen through a 1080 x 1920
//! canvas whose camera moves: zoomed out, the whole window is on the canvas with a band above and
//! below it; zoomed in, a part of the window fills the canvas.
//!
//! A [`Camera`] is the logical window point at the middle of the canvas and a zoom (canvas pixels
//! per logical pixel). ffmpeg pads the master above and below to the canvas's shape, so every
//! camera is one crop of the padded picture, scaled to the canvas. [`cmd_file`] writes the crop of
//! every frame in which the camera moves as `sendcmd` lines, `ass_file` (module `series_ass`) the
//! caption bar and the title lines that the `ass` filter burns in, and `ffmpeg_args` (module
//! `series_encode`) the command.
//!
//! Where the camera goes ([`plan`]):
//!
//! - it shows the whole window until the cursor first moves, and again for a whole-window shot;
//! - it follows the cursor, at the zoom where the window's height is the canvas's height: while
//!   the cursor moves in the middle half of the picture the camera rests, and a glide that takes
//!   it out of there centres the camera on where it arrives, so the control it reaches is seen
//!   whole and not at the picture's edge;
//! - typing brings it closer, onto the field that is typed into;
//! - a move that is asked for while another one still runs starts at its own time and takes the
//!   camera over, while the earlier one fades out under it;
//! - a region shot (the tier list and form when a step begins, the stone after a tier is added)
//!   shows that whole region, no closer than typing.
//!
//! A design is one video. `parts` (module `series_encode`) splits a track at the steps the director marked, for a
//! design that is to be filmed in parts; each part is then planned like a video of its own.
//!
//! Pure text and arithmetic: no window and no process, so the unit tests of
//! `pleochroma-cut-test-support` cover it. The caption file is in `series_ass`, the parts and the
//! ffmpeg command in `series_encode`. The arithmetic is written without fused multiply-adds, so
//! a twin in another language gives the same numbers.

use pleochroma::cast::{f64_to_i64, f64_to_u64};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// The canvas of a vertical video, in pixels.
pub const CANVAS: (f64, f64) = (1080.0, 1920.0);
/// The zoom while text is typed: canvas pixels per logical pixel.
pub const ZOOM_DETAIL: f64 = 2.0;
/// The closest a camera may come.
const ZOOM_MAX: f64 = 8.0;
/// How far left of a typed field's middle the camera's middle sits, as a share of the visible
/// width: the labels of a form are left of its fields.
const DETAIL_BIAS: f64 = 0.10;
/// The share of the visible width and height (centred) the cursor may move in while the camera
/// rests; a cursor that leaves it is centred again. Half the picture: what the cursor reaches
/// then has at least a quarter of the picture on each side, so a control or a label beside it
/// is not cut at the edge.
const SAFE: f64 = 0.5;
/// A camera move that no cursor glide times: its usual, shortest and longest time, milliseconds.
const MOVE_MS: f64 = 700.0;
const MOVE_MIN_MS: f64 = 350.0;
const MOVE_MAX_MS: f64 = 1000.0;
/// The caption bar on the canvas: left, top, right, bottom.
pub const BAR: (f64, f64, f64, f64) = (60.0, 250.0, 1020.0, 386.0);
/// The radius of the bar's corners.
pub const BAR_RADIUS: f64 = 34.0;
/// How long a caption or a title fades in and out, milliseconds.
pub const FADE_MS: u64 = 160;
/// How far under the window the footer line stands.
pub const FOOTER_GAP: f64 = 70.0;
/// The color of the bands above and below the window, as ffmpeg writes it.
pub const BAND: &str = "0x090B10";

/// What a recording logged for the vertical pass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// Frames per second of the master.
    pub fps: u32,
    /// The window's size in logical pixels.
    pub window: (f64, f64),
    /// Pixels of the master per logical pixel.
    pub scale: f64,
    /// How many frames the master has.
    pub frames: u64,
    /// The title that stands above the window while the whole window shows.
    pub title: String,
    /// The line under the window while the whole window shows; empty for none.
    #[serde(default)]
    pub footer: String,
    /// The font family of the captions.
    pub font: String,
    /// What happened, in the order it happened.
    pub events: Vec<Event>,
}

/// One thing a recording logged. Times are milliseconds of video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    /// The cursor glides from `from_ms` on and arrives at (`x`, `y`) at `to_ms`.
    Cursor {
        /// When the glide starts.
        from_ms: u64,
        /// When the cursor arrives.
        to_ms: u64,
        /// Where it arrives, logical pixels.
        x: f64,
        /// Where it arrives, logical pixels.
        y: f64,
    },
    /// Text is typed into the field at (`x`, `y`).
    Type {
        /// When the first key is pressed.
        from_ms: u64,
        /// When the last key is released.
        to_ms: u64,
        /// The field's middle, logical pixels.
        x: f64,
        /// The field's middle, logical pixels.
        y: f64,
    },
    /// The director asks for a shot.
    Shot {
        /// When.
        t: u64,
        /// What it shows.
        shot: ShotKind,
        /// The region of a [`ShotKind::Region`] shot: left, top, width, height, logical pixels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rect: Option<[f64; 4]>,
    },
    /// A step begins: the two lines of the caption bar.
    Step {
        /// When.
        t: u64,
        /// The bar's first line.
        title: String,
        /// The bar's second line; empty for none.
        #[serde(default)]
        detail: String,
        /// Whether a part of the video starts with this step ([`crate::series_encode::parts`]).
        /// The director holds the whole window before and after such a step.
        #[serde(default)]
        opens_part: bool,
    },
}

/// What a shot shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShotKind {
    /// The whole window, with the title above it.
    Whole,
    /// A region of the window.
    Region,
}

/// The logical window point at the middle of the canvas, and the zoom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// The point's x, logical pixels.
    pub x: f64,
    /// The point's y, logical pixels.
    pub y: f64,
    /// Canvas pixels per logical pixel.
    pub zoom: f64,
}

/// One camera move to `to`, between `start` and `stop`.
///
/// It sets off from wherever the camera is; when the move before it still runs, that one fades
/// out under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// When the move starts, milliseconds.
    pub start: u64,
    /// When it ends.
    pub stop: u64,
    /// The camera at the end.
    pub to: Camera,
}

/// The sizes the pass works with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    /// The window's size in logical pixels.
    pub window: (f64, f64),
    scale: f64,
    /// The zoom that shows the whole window.
    pub whole: f64,
    /// The zoom at which the window's height is the canvas's height.
    pub fill: f64,
    /// The master's size in pixels.
    pub master: (i64, i64),
    /// The height of the padded master.
    pub padded_h: i64,
    /// The height of the band above the window in the padded master.
    pub pad_top: i64,
}

/// What the pass shows, worked out from a track.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The sizes.
    pub geometry: Geometry,
    /// The camera moves, in order; between two moves the camera rests.
    pub segments: Vec<Segment>,
    /// The caption bar: when a caption starts, and its two lines.
    pub steps: Vec<(u64, String, String)>,
    /// When the whole window shows with the title above it: start and end. The spans never
    /// overlap.
    pub wholes: Vec<(u64, u64)>,
    /// The length of the video, milliseconds.
    pub end_ms: u64,
}

/// A whole number of pixels from a pixel count (the saturating cast of `pleochroma::cast`).
#[must_use]
pub fn to_i64(value: f64) -> i64 {
    f64_to_i64(value)
}

/// A whole number of milliseconds from a clamped, positive count.
fn to_u64(value: f64) -> u64 {
    f64_to_u64(value)
}

/// The nearest even whole number (a half rounds up): what a 4:2:0 picture can be cropped at.
fn even(value: f64) -> i64 {
    to_i64((value / 2.0 + 0.5).floor()) * 2
}

/// `a` moved towards `b` by the share `t`.
const fn lerp(a: f64, b: f64, t: f64) -> f64 {
    let step = (b - a) * t;
    a + step
}

/// Slow at both ends: `0` at `0`, `1` at `1`.
const fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    let twice = 2.0 * t;
    t * t * (3.0 - twice)
}

/// The camera between `a` and `b`. The middle moves evenly and the zoom by the same ratio per
/// step, so a zoom looks even.
fn between(a: Camera, b: Camera, t: f64) -> Camera {
    let t = ease(t);
    Camera {
        x: lerp(a.x, b.x, t),
        y: lerp(a.y, b.y, t),
        zoom: a.zoom * (b.zoom / a.zoom).powf(t),
    }
}

impl Geometry {
    /// The sizes for a window of `window` logical pixels whose master has `scale` pixels per
    /// logical pixel.
    #[must_use]
    pub fn new(window: (f64, f64), scale: f64) -> Self {
        let master = (even(window.0 * scale), even(window.1 * scale));
        let tall = master.0 as f64 * CANVAS.1 / CANVAS.0;
        let padded_h = even((tall / 2.0).ceil() * 2.0);
        Self {
            window,
            scale,
            whole: CANVAS.0 / window.0,
            fill: CANVAS.1 / window.1,
            master,
            padded_h,
            pad_top: even((padded_h - master.1) as f64 / 2.0),
        }
    }

    /// The camera that shows the whole window.
    #[must_use]
    pub const fn whole_camera(&self) -> Camera {
        Camera {
            x: self.window.0 / 2.0,
            y: self.window.1 / 2.0,
            zoom: self.whole,
        }
    }

    /// `camera` with a zoom between the whole window and the closest allowed, moved so that the
    /// window covers the canvas wherever it is large enough to; where it is not, it is centred.
    #[must_use]
    pub const fn clamp(&self, camera: Camera) -> Camera {
        let zoom = camera.zoom.clamp(self.whole, ZOOM_MAX);
        let (w, h) = (CANVAS.0 / zoom, CANVAS.1 / zoom);
        let x = if w <= self.window.0 {
            camera.x.clamp(w / 2.0, self.window.0 - w / 2.0)
        } else {
            self.window.0 / 2.0
        };
        let y = if h <= self.window.1 {
            camera.y.clamp(h / 2.0, self.window.1 - h / 2.0)
        } else {
            self.window.1 / 2.0
        };
        Camera { x, y, zoom }
    }

    /// `camera` moved, not resized, so that it centres `point` along each axis on which `point`
    /// is outside the middle [`SAFE`] share of what it shows; along an axis on which it is
    /// inside, the camera stays.
    #[must_use]
    pub fn include(&self, camera: Camera, point: (f64, f64)) -> Camera {
        let (w, h) = (CANVAS.0 / camera.zoom * SAFE, CANVAS.1 / camera.zoom * SAFE);
        let follow = |value: f64, centre: f64, size: f64| {
            if (value - centre).abs() > size / 2.0 {
                value
            } else {
                centre
            }
        };
        self.clamp(Camera {
            x: follow(point.0, camera.x, w),
            y: follow(point.1, camera.y, h),
            zoom: camera.zoom,
        })
    }

    /// The crop of the padded master that shows `camera`: width, height, left, top, all even.
    #[must_use]
    pub fn crop(&self, camera: Camera) -> [i64; 4] {
        let camera = self.clamp(camera);
        let (w, h) = (CANVAS.0 / camera.zoom, CANVAS.1 / camera.zoom);
        let crop_w = even(w * self.scale).min(self.master.0);
        let crop_h = even(h * self.scale).min(self.padded_h);
        let left = (camera.x - w / 2.0) * self.scale;
        let top = (camera.y - h / 2.0) * self.scale;
        let x = even(left).clamp(0, self.master.0 - crop_w);
        let y = even(top + self.pad_top as f64).clamp(0, self.padded_h - crop_h);
        [crop_w, crop_h, x, y]
    }

    /// How long a camera move that no cursor glide times takes: longer for a longer way or a
    /// larger change of zoom.
    fn move_ms(&self, a: Camera, b: Camera) -> u64 {
        let way = (b.x - a.x).hypot(b.y - a.y) / self.window.0;
        let zoom = (b.zoom / a.zoom).ln().abs();
        let by_way = way * 1.4;
        let by_zoom = zoom * 0.9;
        to_u64((MOVE_MS * (by_way + by_zoom)).clamp(MOVE_MIN_MS, MOVE_MAX_MS))
    }
}

/// The camera at `ms`, when `started` are the moves that have begun by then.
fn camera_after(geometry: &Geometry, started: &[Segment], ms: f64) -> Camera {
    let ended = started
        .iter()
        .rposition(|segment| segment.stop as f64 <= ms);
    let rest = ended.map_or_else(|| geometry.whole_camera(), |index| started[index].to);
    let running = &started[ended.map_or_default(|index| index + 1)..];
    running.iter().fold(rest, |camera, segment| {
        let (start, stop) = (segment.start as f64, segment.stop as f64);
        between(camera, segment.to, (ms - start) / (stop - start))
    })
}

/// Adds the move to `target` between `start` and `stop`, but never shorter than `MOVE_MIN_MS`.
///
/// A move that still runs is taken over.
fn push_move(
    geometry: &Geometry,
    segments: &mut Vec<Segment>,
    camera: &mut Camera,
    start: u64,
    stop: u64,
    target: Camera,
) {
    let target = geometry.clamp(target);
    let start = segments.last().map_or(start, |last| start.max(last.start));
    let stop = stop.max(start + to_u64(MOVE_MIN_MS));
    if target != *camera {
        segments.push(Segment {
            start,
            stop,
            to: target,
        });
        *camera = target;
    }
}

/// The camera a cursor at `point` asks for: `camera`, centred on the cursor where it left the
/// middle of the picture ([`Geometry::include`]), and no farther away than the cursor's zoom.
fn cursor_target(geometry: &Geometry, camera: Camera, point: (f64, f64)) -> Camera {
    // Out of a whole-window shot the camera comes in on the way.
    let base = if camera.zoom > geometry.whole * 1.01 {
        Camera {
            zoom: camera.zoom.max(geometry.fill),
            ..camera
        }
    } else {
        Camera {
            x: point.0,
            y: point.1,
            zoom: geometry.fill,
        }
    };
    geometry.include(geometry.clamp(base), point)
}

/// The camera that shows a region (left, top, width, height) whole: as close as it fits, no
/// closer than typing comes.
///
/// A region wider than the picture shows with the bands above and below the window.
const fn region_camera([x, y, w, h]: [f64; 4]) -> Camera {
    let fit = (CANVAS.0 / w).min(CANVAS.1 / h);
    Camera {
        x: x + w / 2.0,
        y: y + h / 2.0,
        zoom: fit.min(ZOOM_DETAIL),
    }
}

/// When the whole window shows: the span that is open now, and the ones that have ended.
struct WholeSpans {
    open: Option<u64>,
    ended: Vec<(u64, u64)>,
}

impl WholeSpans {
    /// The spans of a video that has just started, on the whole window.
    const fn starting() -> Self {
        Self {
            open: Some(0),
            ended: Vec::new(),
        }
    }

    /// The whole window shows from `t` on, unless it shows already.
    const fn begin(&mut self, t: u64) {
        if self.open.is_none() {
            self.open = Some(t);
        }
    }

    /// The camera leaves the whole window at `t`. A span too short for the title to fade in and
    /// out is dropped.
    fn leave(&mut self, t: u64) {
        if let Some(start) = self.open.take()
            && t >= start + 2 * FADE_MS
        {
            self.ended.push((start, t));
        }
    }

    /// The spans of a video that ends at `end_ms`.
    fn finish(mut self, end_ms: u64) -> Vec<(u64, u64)> {
        self.leave(end_ms);
        self.ended
    }
}

/// Where the camera goes and what the captions say, for `track`.
#[must_use]
pub fn plan(track: &Track) -> Plan {
    let geometry = Geometry::new(track.window, track.scale);
    let end_ms = track.frames * 1000 / u64::from(track.fps.max(1));
    let mut camera = geometry.whole_camera();
    let mut segments: Vec<Segment> = Vec::new();
    let mut steps: Vec<(u64, String, String)> = Vec::new();
    let mut wholes = WholeSpans::starting();
    for event in &track.events {
        match event {
            Event::Cursor {
                from_ms,
                to_ms,
                x,
                y,
            } => {
                wholes.leave(*from_ms);
                let target = cursor_target(&geometry, camera, (*x, *y));
                push_move(
                    &geometry,
                    &mut segments,
                    &mut camera,
                    *from_ms,
                    *to_ms,
                    target,
                );
            }
            Event::Type {
                from_ms,
                to_ms,
                x,
                y,
            } => {
                wholes.leave(*from_ms);
                let aside = DETAIL_BIAS * CANVAS.0 / ZOOM_DETAIL;
                let target = geometry.clamp(Camera {
                    x: *x - aside,
                    y: *y,
                    zoom: ZOOM_DETAIL,
                });
                let stop = (*to_ms).min(*from_ms + geometry.move_ms(camera, target));
                push_move(
                    &geometry,
                    &mut segments,
                    &mut camera,
                    *from_ms,
                    stop,
                    target,
                );
            }
            Event::Shot { t, shot, rect } => {
                let target = match (shot, rect) {
                    (ShotKind::Region, Some(region)) if region[2] > 0.0 && region[3] > 0.0 => {
                        wholes.leave(*t);
                        region_camera(*region)
                    }
                    _ => {
                        wholes.begin(*t);
                        geometry.whole_camera()
                    }
                };
                let target = geometry.clamp(target);
                let stop = *t + geometry.move_ms(camera, target);
                push_move(&geometry, &mut segments, &mut camera, *t, stop, target);
            }
            Event::Step {
                t, title, detail, ..
            } => steps.push((*t, title.clone(), detail.clone())),
        }
    }
    Plan {
        geometry,
        segments,
        steps,
        wholes: wholes.finish(end_ms),
        end_ms,
    }
}

impl Plan {
    /// The camera at `ms` milliseconds of video.
    #[must_use]
    pub fn camera_at(&self, ms: f64) -> Camera {
        let begun = self
            .segments
            .partition_point(|segment| segment.start as f64 <= ms);
        camera_after(&self.geometry, &self.segments[..begun], ms)
    }

    /// The crop of frame `n` (its middle is the moment that counts).
    #[must_use]
    pub fn crop_of_frame(&self, n: u64, fps: u32) -> [i64; 4] {
        let odd = 2 * n + 1;
        let ms = odd as f64 * 500.0 / f64::from(fps.max(1));
        self.geometry.crop(self.camera_at(ms))
    }
}

/// [`Plan::camera_at`] for moments that come in time order.
///
/// It is a forward cursor over the segments, so a long video costs one pass over the moves and
/// not one per frame. A moment earlier than the last one starts the cursor again, so random
/// access gives the same camera as [`Plan::camera_at`].
#[derive(Debug, Clone)]
pub struct CameraCursor<'a> {
    plan: &'a Plan,
    /// The first segment that had not started at the last moment.
    next: usize,
    last_ms: f64,
    examined: usize,
}

impl Plan {
    /// A cursor for frames in time order.
    #[must_use]
    pub const fn cursor(&self) -> CameraCursor<'_> {
        CameraCursor {
            plan: self,
            next: 0,
            last_ms: 0.0,
            examined: 0,
        }
    }
}

impl CameraCursor<'_> {
    /// The camera at `ms`: what [`Plan::camera_at`] gives.
    pub fn camera_at(&mut self, ms: f64) -> Camera {
        if ms < self.last_ms {
            self.next = 0;
        }
        self.last_ms = ms;
        let plan = self.plan;
        while let Some(segment) = plan.segments.get(self.next) {
            self.examined += 1;
            if ms < segment.start as f64 {
                break;
            }
            self.next += 1;
        }
        camera_after(&plan.geometry, &plan.segments[..self.next], ms)
    }

    /// The crop of frame `n` ([`Plan::crop_of_frame`]).
    pub fn crop_of_frame(&mut self, n: u64, fps: u32) -> [i64; 4] {
        let odd = 2 * n + 1;
        let ms = odd as f64 * 500.0 / f64::from(fps.max(1));
        let camera = self.camera_at(ms);
        self.plan.geometry.crop(camera)
    }

    /// How many segment starts the cursor has looked at in all.
    #[must_use]
    pub const fn examined(&self) -> usize {
        self.examined
    }
}

/// The `sendcmd` file of `plan` for a master of `frames` frames, and the crop of the first frame.
///
/// One line per frame whose crop differs from the frame before it, each half a frame early, so
/// the frame's own time is inside the line's interval.
#[must_use]
pub fn cmd_file(plan: &Plan, frames: u64, fps: u32) -> (String, [i64; 4]) {
    let first = plan.crop_of_frame(0, fps);
    let mut cursor = plan.cursor();
    let mut last = first;
    let mut text = String::new();
    for n in 1..frames {
        let crop = cursor.crop_of_frame(n, fps);
        if crop != last {
            let at = (n as f64 - 0.5) / f64::from(fps.max(1));
            let _ = writeln!(
                text,
                "{at:.5} crop@cam w {}, crop@cam h {}, crop@cam x {}, crop@cam y {};",
                crop[0], crop[1], crop[2], crop[3]
            );
            last = crop;
        }
    }
    (text, first)
}
