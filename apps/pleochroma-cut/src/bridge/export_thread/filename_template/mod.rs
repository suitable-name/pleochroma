//! Configurable export filename templates: `{design}`, `{material}`, `{spp}`, and
//! friends, resolved to a filesystem-safe name inside the user's configured export directory.
//!
//! [`TemplateContext`] is built in `gui::render::render_export` (its `queue` and `wiring`
//! submodules), which has the selected design, material and export request, and passed in
//! fully resolved.
//!
//! # Untrusted design names
//!
//! `{design}` and `{designer}` come from a catalogue built by scraping web pages, so they are
//! not validated. A title may contain `/`, a trailing dot, a reserved Windows name or `..`.
//! [`portable_file_stem`] runs once over the whole rendered name, so no substitution bypasses it.
//!
//! # Unknown variables
//!
//! Templates are never rejected. An unrecognised `{name}`, or an unmatched `{`, is emitted
//! literally so a typo stays visible; see [`render`].

use crate::local_time::WallClock;
use pleochroma_formats::native::design::{MAX_FILE_STEM_CHARS, portable_file_stem};
use std::{ffi::OsStr, path::Path, time::SystemTime};

/// The default filename template. `{timestamp}` distinguishes exports made at separate times.
pub const DEFAULT_TEMPLATE: &str = "gem_export_{material}_{width}x{height}_{spp}spp_{timestamp}";

/// The values a filename template may reference, gathered once per export (or per preset in a
/// fan-out export).
///
/// String fields are used raw; [`resolve_export_name`] sanitises the rendered name.
#[derive(Debug, Clone)]
pub struct TemplateContext {
    /// `{design}`: the open design's name without its extension, or the library design's
    /// title; "Untitled design" when nothing names the stone.
    pub design: String,
    /// `{designer}`: the designer the open design's cutting sheet prints, or the library
    /// design's. Empty when not recorded.
    pub designer: String,
    /// `{shape}`: the shape the open design's cutting sheet prints, or the library design's.
    /// Empty when not recorded.
    pub shape: String,
    /// The resolved material's display name (`{material}`) -- e.g. "Diamond" or a
    /// custom material's user-chosen name.
    pub material: String,
    /// `{ri}`: the open design's refractive index with three decimals, as its cutting sheet
    /// prints it, or the library design's text. Not re-formatted here.
    pub ri: String,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Samples per pixel.
    pub spp: u32,
    /// Maximum number of ray bounces per path.
    pub bounces: u32,
    /// The export's color-space label (`{colorspace}`) -- e.g. "sRGB", "Display P3".
    pub colorspace: String,
    /// The lighting preset of this file (`{preset}`). Empty for the base render of a fan-out
    /// export.
    pub preset: String,
    /// What lights this picture: the lighting rig, or the file name of its HDR map
    /// (`{lighting}`).
    pub lighting: String,
    /// Camera yaw in degrees (`{yaw}`), converted from radians by the caller.
    pub yaw_deg: f32,
    /// Camera pitch in degrees.
    pub pitch_deg: f32,
    /// Camera distance from the stone.
    pub distance: f32,
    /// The exposure of the scene (`{exposure}`): it scales the light, the tone map runs at 1.0.
    pub exposure: f32,
}

/// The moment a name is made: the count for `{timestamp}` and the wall clock for `{date}` and
/// `{time}`.
#[derive(Clone, Copy, Debug)]
pub struct NameClock {
    /// Whole seconds since 1970, the value of `{timestamp}`.
    pub unix_seconds: i64,
    /// The clock on this computer's wall at that moment.
    pub wall: WallClock,
}

impl NameClock {
    /// The present moment; the system clock is read once.
    #[must_use]
    pub fn now() -> Self {
        Self::at(SystemTime::now())
    }

    /// The moment `time`; a time before 1970 counts as 0.
    fn at(time: SystemTime) -> Self {
        let unix_seconds = time
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs().cast_signed());
        Self {
            unix_seconds,
            wall: WallClock::at(unix_seconds),
        }
    }
}

/// Resolves one `{name}` template variable against `ctx`/`now`, or `None` for a name
/// this module doesn't recognise -- see [`render`] for what the caller does with `None`.
fn substitute(name: &str, ctx: &TemplateContext, now: NameClock) -> Option<String> {
    Some(match name {
        "design" => ctx.design.clone(),
        "designer" => ctx.designer.clone(),
        "shape" => ctx.shape.clone(),
        "material" => ctx.material.clone(),
        "ri" => ctx.ri.clone(),
        "width" => ctx.width.to_string(),
        "height" => ctx.height.to_string(),
        "spp" => ctx.spp.to_string(),
        "bounces" => ctx.bounces.to_string(),
        "colorspace" => ctx.colorspace.clone(),
        "preset" => ctx.preset.clone(),
        "lighting" => ctx.lighting.clone(),
        // One decimal place: enough to distinguish two poses without `f32`'s full
        // precision noise (`48.300004`).
        "yaw" => format!("{:.1}", ctx.yaw_deg),
        "pitch" => format!("{:.1}", ctx.pitch_deg),
        "distance" => format!("{:.2}", ctx.distance),
        "exposure" => format!("{:.2}", ctx.exposure),
        "date" => now.wall.date_text(),
        // Dashes, not colons: `:` is one of the characters the stem rule would
        // otherwise replace.
        "time" => {
            let (.., hour, minute, second) = now.wall.civil();
            format!("{hour:02}-{minute:02}-{second:02}")
        }
        "timestamp" => now.unix_seconds.to_string(),
        _ => return None,
    })
}

/// Substitutes every `{variable}` in `template` against `ctx`/`now`.
///
/// Anything unrecognised -- a misspelled variable, or a stray `{` with no matching `}` --
/// is left exactly as written, so a typo stays visible rather than vanishing.
///
/// The caller passes the moment `now`, so that a test can fix both the time and the zone.
#[must_use]
pub fn render(template: &str, ctx: &TemplateContext, now: NameClock) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            // Unterminated `{`: emit it and everything after literally.
            out.push('{');
            out.push_str(after_open);
            rest = "";
            continue;
        };
        let name = &after_open[..close];
        if let Some(value) = substitute(name, ctx, now) {
            out.push_str(&value);
        } else {
            out.push('{');
            out.push_str(name);
            out.push('}');
        }
        rest = &after_open[close + 1..];
    }
    out.push_str(rest);
    out
}

/// The rendered name as a safe PNG file name.
///
/// A name that ends in `.png` (any case: a template ending in it, or a `{design}` that holds
/// it) keeps that suffix and is not given a second one. The stem in front follows
/// [`portable_file_stem`] at 120 characters; an empty stem becomes `export`.
fn png_file_name(rendered: &str) -> String {
    let rendered = rendered.trim_end_matches(['.', ' ']);
    let (stem, suffix) = match rendered.as_bytes().last_chunk::<4>() {
        Some(tail) if tail.eq_ignore_ascii_case(b".png") => rendered.split_at(rendered.len() - 4),
        _ => (rendered, ".png"),
    };
    let stem = portable_file_stem(stem, MAX_FILE_STEM_CHARS);
    let stem = if stem.is_empty() { "export" } else { &stem };
    format!("{stem}{suffix}")
}

/// Renders the template to a single safe filename with a PNG extension.
///
/// # Panics
///
/// Panics if sanitizing leaves a path separator or a name that cannot be joined as a
/// single filename. Both cases are unreachable for names returned by the sanitizer.
#[must_use]
pub fn resolve_export_name(template: &str, ctx: &TemplateContext) -> String {
    let rendered = render(template, ctx, NameClock::now());
    let name = png_file_name(&rendered);
    assert!(
        !name.contains(['/', '\\']) && Path::new(&name).file_name() == Some(OsStr::new(&name)),
        "sanitized still filename must be a single safe component: {name:?}"
    );
    name
}

#[cfg(test)]
mod tests;
