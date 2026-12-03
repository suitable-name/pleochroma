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
//! every frame in which the camera moves as `sendcmd` lines, [`ass_file`] the caption bar and the
//! title lines that the `ass` filter burns in, and [`ffmpeg_args`] the command.
//!
//! Where the camera goes ([`plan`]):
//!
//! - it shows the whole window until the cursor first moves, and again for a whole-window shot;
//! - it follows the cursor, at the zoom where the window's height is the canvas's height: while
//!   the cursor moves in the middle half of the picture the camera rests, and a glide that takes
//!   it out of there centres the camera on where it arrives, so the control it reaches is seen
//!   whole and not at the picture's edge;
//! - typing brings it closer, onto the field that is typed into;
//! - a region shot (the stone after a tier is added) shows that region.
//!
//! A design is one video. [`parts`] splits a track at the steps the director marked, for a
//! design that is to be filmed in parts; each part is then planned like a video of its own.
//!
//! Pure text and arithmetic: no window and no process, so the unit tests of
//! `tutorial_videos_targets` cover it. The arithmetic is written without fused multiply-adds, so
//! a twin in another language gives the same numbers.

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
const BAR: (f64, f64, f64, f64) = (60.0, 250.0, 1020.0, 386.0);
/// The radius of the bar's corners.
const BAR_RADIUS: f64 = 34.0;
/// How long a caption or a title fades in and out, milliseconds.
const FADE_MS: u64 = 160;
/// How far under the window the footer line stands.
const FOOTER_GAP: f64 = 70.0;
/// How long before the end of a part that another part follows the whole window shows again.
const PART_OUTRO_MS: u64 = 1300;
/// The colour of the bands above and below the window, as ffmpeg writes it.
const BAND: &str = "0x090B10";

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
        /// Whether a new part of the video starts with this step ([`parts`]).
        #[serde(default)]
        cut: bool,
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

/// One camera move: from `from` at `start` to `to` at `stop`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// When the move starts, milliseconds.
    pub start: u64,
    /// When it ends.
    pub stop: u64,
    /// The camera at the start.
    pub from: Camera,
    /// The camera at the end.
    pub to: Camera,
}

/// The sizes the pass works with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    window: (f64, f64),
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
    /// When the whole window shows with the title above it: start and end.
    pub wholes: Vec<(u64, u64)>,
    /// The length of the video, milliseconds.
    pub end_ms: u64,
}

/// A whole number of pixels from a pixel count.
#[expect(
    clippy::cast_possible_truncation,
    reason = "pixel counts and drawing coordinates of a video frame, far below 2^53"
)]
const fn to_i64(value: f64) -> i64 {
    value as i64
}

/// A whole number of milliseconds from a clamped, positive count.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a duration clamped between two positive bounds"
)]
const fn to_u64(value: f64) -> u64 {
    value as u64
}

/// The nearest even whole number (a half rounds up): what a 4:2:0 picture can be cropped at.
const fn even(value: f64) -> i64 {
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
    pub const fn new(window: (f64, f64), scale: f64) -> Self {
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

/// Adds the move to `target` between `start` and `stop`, after the move before it has ended.
fn push_move(
    geometry: &Geometry,
    segments: &mut Vec<Segment>,
    camera: &mut Camera,
    start: u64,
    stop: u64,
    target: Camera,
) {
    let target = geometry.clamp(target);
    let start = segments.last().map_or(start, |last| start.max(last.stop));
    let stop = stop.max(start + 1);
    if target != *camera {
        segments.push(Segment {
            start,
            stop,
            from: *camera,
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

/// The camera that shows a region (left, top, width, height): as close as the region fits, no
/// closer than typing comes and no farther away than the cursor's zoom.
const fn region_camera(geometry: &Geometry, [x, y, w, h]: [f64; 4]) -> Camera {
    let fit = (CANVAS.0 / w).min(CANVAS.1 / h);
    Camera {
        x: x + w / 2.0,
        y: y + h / 2.0,
        zoom: fit.min(ZOOM_DETAIL).max(geometry.fill),
    }
}

/// When the whole window shows long enough for its title: from each of `starts` until the camera
/// next leaves it (`leaves`), or until the video ends at `end_ms`.
fn whole_spans(starts: &[u64], leaves: &[u64], end_ms: u64) -> Vec<(u64, u64)> {
    starts
        .iter()
        .filter_map(|&start| {
            let stop = leaves
                .iter()
                .copied()
                .filter(|&leave| leave > start)
                .min()
                .unwrap_or(end_ms);
            (stop >= start + 2 * FADE_MS).then_some((start, stop))
        })
        .collect()
}

/// Where the camera goes and what the captions say, for `track`.
#[must_use]
pub fn plan(track: &Track) -> Plan {
    let geometry = Geometry::new(track.window, track.scale);
    let end_ms = track.frames * 1000 / u64::from(track.fps.max(1));
    let mut camera = geometry.whole_camera();
    let mut segments: Vec<Segment> = Vec::new();
    let mut steps: Vec<(u64, String, String)> = Vec::new();
    // When the whole window starts to show, and when the camera leaves it.
    let mut whole_starts = vec![0_u64];
    let mut leaves: Vec<u64> = Vec::new();
    for event in &track.events {
        match event {
            Event::Cursor {
                from_ms,
                to_ms,
                x,
                y,
            } => {
                leaves.push(*from_ms);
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
                leaves.push(*from_ms);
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
                        leaves.push(*t);
                        region_camera(&geometry, *region)
                    }
                    _ => {
                        if *t > 0 {
                            whole_starts.push(*t);
                        }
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
    let wholes = whole_spans(&whole_starts, &leaves, end_ms);
    Plan {
        geometry,
        segments,
        steps,
        wholes,
        end_ms,
    }
}

impl Plan {
    /// The camera at `ms` milliseconds of video.
    #[must_use]
    pub fn camera_at(&self, ms: f64) -> Camera {
        let mut current = self.geometry.whole_camera();
        for segment in &self.segments {
            let (start, stop) = (segment.start as f64, segment.stop as f64);
            if ms < start {
                break;
            }
            current = if ms < stop {
                between(segment.from, segment.to, (ms - start) / (stop - start))
            } else {
                segment.to
            };
        }
        current
    }

    /// The crop of frame `n` (its middle is the moment that counts).
    #[must_use]
    pub fn crop_of_frame(&self, n: u64, fps: u32) -> [i64; 4] {
        let odd = 2 * n + 1;
        let ms = odd as f64 * 500.0 / f64::from(fps.max(1));
        self.geometry.crop(self.camera_at(ms))
    }
}

/// The `sendcmd` file of `plan` for a master of `frames` frames, and the crop of the first frame.
///
/// One line per frame whose crop differs from the frame before it, each half a frame early, so
/// the frame's own time is inside the line's interval.
#[must_use]
pub fn cmd_file(plan: &Plan, frames: u64, fps: u32) -> (String, [i64; 4]) {
    let first = plan.crop_of_frame(0, fps);
    let mut last = first;
    let mut text = String::new();
    for n in 1..frames {
        let crop = plan.crop_of_frame(n, fps);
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

/// A time as the `ass` format writes it: `h:mm:ss.cc`.
fn ass_time(ms: u64) -> String {
    format!(
        "{}:{:02}:{:02}.{:02}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000 / 10
    )
}

/// A rounded rectangle as an `ass` drawing.
fn rounded_box((x0, y0, x1, y1): (f64, f64, f64, f64), r: f64) -> String {
    let k = r * 0.5523;
    let p = to_i64;
    format!(
        "m {} {} l {} {} b {} {} {} {} {} {} l {} {} b {} {} {} {} {} {} \
         l {} {} b {} {} {} {} {} {} l {} {} b {} {} {} {} {} {}",
        p(x0 + r),
        p(y0),
        p(x1 - r),
        p(y0),
        p(x1 - r + k),
        p(y0),
        p(x1),
        p(y0 + r - k),
        p(x1),
        p(y0 + r),
        p(x1),
        p(y1 - r),
        p(x1),
        p(y1 - r + k),
        p(x1 - r + k),
        p(y1),
        p(x1 - r),
        p(y1),
        p(x0 + r),
        p(y1),
        p(x0 + r - k),
        p(y1),
        p(x0),
        p(y1 - r + k),
        p(x0),
        p(y1 - r),
        p(x0),
        p(y0 + r),
        p(x0),
        p(y0 + r - k),
        p(x0 + r - k),
        p(y0),
        p(x0 + r),
        p(y0)
    )
}

/// `text` without what the `ass` format reads as markup.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\\' => '/',
            '{' => '(',
            '}' => ')',
            '\n' | '\r' => ' ',
            other => other,
        })
        .collect()
}

/// The `ass` file of `plan`: the caption bar with its two lines per step, and the title and the
/// footer while the whole window shows.
#[must_use]
pub fn ass_file(plan: &Plan, track: &Track) -> String {
    let font = clean(&track.font).replace(',', " ");
    // The window as the whole-window shot shows it: a strip across the middle of the canvas.
    let strip_h = plan.geometry.window.1 * plan.geometry.whole;
    let strip_top = (CANVAS.1 - strip_h) / 2.0;
    let strip_bottom = CANVAS.1 - strip_top;
    let mut text = String::new();
    let _ = writeln!(
        text,
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {}\nPlayResY: {}\nWrapStyle: 2\n\
         ScaledBorderAndShadow: yes\n\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, \
         BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, \
         BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding",
        to_i64(CANVAS.0),
        to_i64(CANVAS.1)
    );
    // Colours are &HAABBGGRR: the bar is the app's panel colour with its accent as the edge.
    for (name, size, colour, edge, bold, outline, align) in [
        ("Bar", 10, "&H00241A16", "&H00F6823B", 0, 2, 7),
        ("Step", 46, "&H00F8F3F0", "&H00000000", -1, 0, 5),
        ("Detail", 32, "&H00B8A69A", "&H00000000", 0, 0, 5),
        ("Title", 84, "&H00F8F3F0", "&H00100B09", -1, 0, 5),
        ("Footer", 40, "&H00B8A69A", "&H00100B09", 0, 0, 5),
    ] {
        let _ = writeln!(
            text,
            "Style: {name},{font},{size},{colour},&H00000000,{edge},&H00000000,{bold},0,0,0,100,\
             100,0,0,1,{outline},0,{align},0,0,0,1"
        );
    }
    let _ = writeln!(
        text,
        "\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"
    );
    let fade = format!("\\fad({FADE_MS},{FADE_MS})");
    let middle = to_i64(f64::midpoint(BAR.0, BAR.2));
    let bar = rounded_box(BAR, BAR_RADIUS);
    for (index, (start, title, detail)) in plan.steps.iter().enumerate() {
        let stop = plan.steps.get(index + 1).map_or(plan.end_ms, |next| next.0);
        let (from, to) = (ass_time(*start), ass_time(stop));
        let _ = writeln!(
            text,
            "Dialogue: 0,{from},{to},Bar,,0,0,0,,{{\\an7\\pos(0,0){fade}\\p1}}{bar}{{\\p0}}"
        );
        if detail.is_empty() {
            let _ = writeln!(
                text,
                "Dialogue: 1,{from},{to},Step,,0,0,0,,{{\\an5\\pos({middle},{}){fade}}}{}",
                to_i64(f64::midpoint(BAR.1, BAR.3)),
                clean(title)
            );
        } else {
            let _ = writeln!(
                text,
                "Dialogue: 1,{from},{to},Step,,0,0,0,,{{\\an5\\pos({middle},{}){fade}}}{}",
                to_i64(BAR.1 + 48.0),
                clean(title)
            );
            let _ = writeln!(
                text,
                "Dialogue: 1,{from},{to},Detail,,0,0,0,,{{\\an5\\pos({middle},{}){fade}}}{}",
                to_i64(BAR.1 + 100.0),
                clean(detail)
            );
        }
    }
    let slow = format!("\\fad({FADE_MS},{})", 2 * FADE_MS);
    let centre = to_i64(CANVAS.0 / 2.0);
    for (start, stop) in &plan.wholes {
        let (from, to) = (ass_time(*start), ass_time(*stop));
        if !track.title.is_empty() {
            let _ = writeln!(
                text,
                "Dialogue: 1,{from},{to},Title,,0,0,0,,{{\\an5\\pos({centre},{}){slow}}}{}",
                to_i64(f64::midpoint(BAR.3, strip_top) + 10.0),
                clean(&track.title)
            );
        }
        if !track.footer.is_empty() {
            let _ = writeln!(
                text,
                "Dialogue: 1,{from},{to},Footer,,0,0,0,,{{\\an5\\pos({centre},{}){slow}}}{}",
                to_i64(strip_bottom + FOOTER_GAP),
                clean(&track.footer)
            );
        }
    }
    text
}

/// One part of a design video.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// The part's own track: its times count from the part's first frame.
    pub track: Track,
    /// The frame of the master the part starts at.
    pub first_frame: u64,
}

/// When `event` happens (a glide and typing: when they start).
const fn time_of(event: &Event) -> u64 {
    match event {
        Event::Cursor { from_ms, .. } | Event::Type { from_ms, .. } => *from_ms,
        Event::Shot { t, .. } | Event::Step { t, .. } => *t,
    }
}

/// `event` as it reads in a part that starts `by` milliseconds into the video.
fn shifted(event: &Event, by: u64) -> Event {
    let mut moved = event.clone();
    match &mut moved {
        Event::Cursor { from_ms, to_ms, .. } | Event::Type { from_ms, to_ms, .. } => {
            *from_ms = from_ms.saturating_sub(by);
            *to_ms = to_ms.saturating_sub(by);
        }
        Event::Shot { t, .. } | Event::Step { t, .. } => *t = t.saturating_sub(by),
    }
    moved
}

/// The parts of `track`: a new part starts with every step marked as a cut.
///
/// A track without such a step is one part, the track itself. Otherwise every part starts on
/// the whole window, every part but the last ends on it, and the footer says which part of
/// how many it is.
#[must_use]
pub fn parts(track: &Track) -> Vec<Part> {
    let fps = u64::from(track.fps.max(1));
    let mut bounds = vec![0_u64];
    for event in &track.events {
        if let Event::Step { t, cut: true, .. } = event {
            let frame = *t * fps / 1000;
            if frame > *bounds.last().unwrap_or(&0) && frame < track.frames {
                bounds.push(frame);
            }
        }
    }
    if bounds.len() == 1 {
        return vec![Part {
            track: track.clone(),
            first_frame: 0,
        }];
    }
    bounds.push(track.frames);
    let count = bounds.len() - 1;
    bounds
        .windows(2)
        .enumerate()
        .map(|(index, pair)| {
            let (first, last) = (pair[0], pair[1]);
            let (start, stop) = (first * 1000 / fps, last * 1000 / fps);
            let mut events: Vec<Event> = track
                .events
                .iter()
                .filter(|event| (start..stop).contains(&time_of(event)))
                .map(|event| shifted(event, start))
                .collect();
            if index > 0 {
                events.insert(
                    0,
                    Event::Shot {
                        t: 0,
                        shot: ShotKind::Whole,
                        rect: None,
                    },
                );
            }
            let length = stop - start;
            if index + 1 < count && length > 2 * PART_OUTRO_MS {
                let at = length - PART_OUTRO_MS;
                let place = events
                    .iter()
                    .position(|event| time_of(event) > at)
                    .unwrap_or(events.len());
                events.insert(
                    place,
                    Event::Shot {
                        t: at,
                        shot: ShotKind::Whole,
                        rect: None,
                    },
                );
            }
            let part = format!("Part {} of {count}", index + 1);
            let footer = if track.footer.is_empty() {
                part
            } else {
                format!("{part} \u{b7} {}", track.footer)
            };
            Part {
                track: Track {
                    frames: last - first,
                    footer,
                    events,
                    ..track.clone()
                },
                first_frame: first,
            }
        })
        .collect()
}

/// The file names of one ffmpeg run.
///
/// They are relative: the run's working folder is the one that holds them, so no path needs
/// escaping inside the filter graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Files<'a> {
    /// The landscape master.
    pub master: &'a str,
    /// The `sendcmd` file ([`cmd_file`]).
    pub commands: &'a str,
    /// The `ass` file ([`ass_file`]); `None` when this ffmpeg cannot burn captions in.
    pub captions: Option<&'a str>,
    /// The vertical video.
    pub output: &'a str,
}

/// The arguments of the ffmpeg run that writes the vertical video from the master.
///
/// `first` is the crop of the first frame ([`cmd_file`]). `slice` is the first frame of the
/// master and the number of frames to take, for a part; `None` takes the whole master.
#[must_use]
pub fn ffmpeg_args(
    plan: &Plan,
    first: [i64; 4],
    fps: u32,
    slice: Option<(u64, u64)>,
    files: Files<'_>,
) -> Vec<String> {
    let Files {
        master,
        commands,
        captions,
        output,
    } = files;
    let geometry = &plan.geometry;
    let mut graph = format!(
        "sendcmd=f={commands},pad={}:{}:0:{}:color={BAND},crop@cam=w={}:h={}:x={}:y={},\
         scale={}:{}:flags=lanczos",
        geometry.master.0,
        geometry.padded_h,
        geometry.pad_top,
        first[0],
        first[1],
        first[2],
        first[3],
        to_i64(CANVAS.0),
        to_i64(CANVAS.1)
    );
    if let Some(captions) = captions {
        let _ = write!(graph, ",ass={captions}");
    }
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-y"]
        .iter()
        .map(|part| (*part).to_owned())
        .collect();
    if let Some((first_frame, _)) = slice {
        let seconds = first_frame as f64 / f64::from(fps.max(1));
        args.extend(["-ss".to_owned(), format!("{seconds:.5}")]);
    }
    args.extend(["-i", master, "-vf", graph.as_str()].map(str::to_owned));
    if let Some((_, frames)) = slice {
        args.extend(["-frames:v".to_owned(), frames.to_string()]);
    }
    args.extend(["-r".to_owned(), fps.to_string()]);
    args.extend(
        [
            "-c:v",
            "libx264",
            "-preset",
            "slow",
            "-crf",
            "18",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            "-an",
            "-f",
            "mp4",
            output,
        ]
        .map(str::to_owned),
    );
    args
}
