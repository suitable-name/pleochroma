//! The key drawn into an exported picture that carries Optical Diagnostics.
//!
//! The legend is a dark panel in the bottom left corner: a title and one row per drawn layer,
//! each with a square of the layer's color and its name. It is drawn once, on the finished
//! picture at its own size (after every band of the diagnostic pass is composed), in the
//! picture's color space.
//!
//! # Layout
//!
//! The text size `em` is a fortieth of the shorter side, between 10 and 64 pixels; the
//! padding is `em / 2`, a row is `em * 3 / 2` high and a swatch is an `em` square. The panel
//! sits `em / 2` from the left and bottom edges; the title is its first row. The swatch of
//! row `i` (the title is row 0) starts one padding into the panel horizontally and
//! `padding + i * row + (row - em) / 2` below its top.
//!
//! A picture that cannot hold the whole panel and its left and bottom margins gets none:
//! [`check_legend_fits`] and [`draw_legend`] refuse it, so no label or swatch is ever cut off.

use pleochroma::{
    color::ColorSpace,
    renderer::optical_overlay::{OpticalPresentation, layer_colors},
};
use pleochroma_solid::text::{Run, Typesetter, Weight, ceil_pixels};
use std::sync::Arc;

use super::{export::to_display_space, patterns::to_byte};

/// The panel's title row.
pub const LEGEND_TITLE: &str = "Optical Diagnostics";

/// The panel's background.
const BACKGROUND: [u8; 3] = [24, 24, 28];

/// The text color.
const TEXT: [u8; 3] = [240, 240, 240];

/// The names of the layers, in [`layer_colors`] order.
const LAYER_NAMES: [&str; 5] = [
    "Windowing (/)",
    "Extinction (X)",
    "Brilliance (Dots)",
    "Fire (Dispersion Potential)",
    "Scintillation",
];

/// The Brilliance row of a picture whose maps came without energies.
const BRILLIANCE_NOT_AVAILABLE: &str = "Brilliance (Not Available)";

/// The name of the neutral stone of the Diagnostic Map.
const NEUTRAL_NAME: &str = "Neutral: no chosen class";

/// The neutral stone's gray (`0.18` of full scale).
const NEUTRAL_RGB: [f32; 3] = [0.18, 0.18, 0.18];

/// One row of the legend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegendEntry {
    /// The layer's name.
    pub label: &'static str,
    /// The layer's color as sRGB bytes.
    pub rgb: [u8; 3],
}

/// The rows of the legend of a picture drawn with `style`.
///
/// Every chosen layer has a row, and the neutral stone when the Diagnostic Map is on. Without
/// `energy_computed` the Brilliance layer is not drawn, and its row says that it is not
/// available.
#[must_use]
pub fn legend_entries(style: OpticalPresentation, energy_computed: bool) -> Vec<LegendEntry> {
    let colors = layer_colors(style.high_contrast);
    let [windowing, extinction, brilliance, fire] = style.layers;
    let chosen = [windowing, extinction, brilliance, fire, style.scintillation];
    let entry = |label, rgb: [f32; 3]| LegendEntry {
        label,
        rgb: rgb.map(|channel| to_byte(channel * 255.0)),
    };
    let mut entries: Vec<LegendEntry> = LAYER_NAMES
        .into_iter()
        .zip(colors)
        .zip(chosen)
        .filter(|&(_, on)| on)
        .map(|((label, rgb), _)| {
            let withheld = !energy_computed && label == LAYER_NAMES[2];
            entry(
                if withheld {
                    BRILLIANCE_NOT_AVAILABLE
                } else {
                    label
                },
                rgb,
            )
        })
        .collect();
    if style.map_mode {
        entries.push(entry(NEUTRAL_NAME, NEUTRAL_RGB));
    }
    entries
}

/// A panel being drawn: straight-alpha RGBA8, opaque.
struct Panel {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
}

impl Panel {
    fn new(width: u32, height: u32) -> Self {
        let [red, green, blue] = BACKGROUND;
        let count = width as usize * height as usize;
        Self {
            pixels: [red, green, blue, 255].repeat(count),
            width,
            height,
        }
    }

    /// Fills the square of side `side` at `(x, y)`.
    fn square(&mut self, (x, y): (u32, u32), side: u32, [red, green, blue]: [u8; 3]) {
        for row in y..(y + side).min(self.height) {
            for column in x..(x + side).min(self.width) {
                let at = (row as usize * self.width as usize + column as usize) * 4;
                if let Some(pixel) = self.pixels.get_mut(at..at + 4) {
                    pixel.copy_from_slice(&[red, green, blue, 255]);
                }
            }
        }
    }
}

/// The measured panel of one legend: its rows shaped at the text size of one picture.
struct Layout {
    entries: Vec<LegendEntry>,
    title: Arc<Run>,
    names: Vec<Arc<Run>>,
    em: u32,
    panel_width: u32,
    panel_height: u32,
}

impl Layout {
    fn new(
        text: &mut Typesetter,
        [width, height]: [u32; 2],
        style: OpticalPresentation,
        energy_computed: bool,
    ) -> Self {
        let entries = legend_entries(style, energy_computed);
        let em = u16::try_from((width.min(height) / 40).clamp(10, 64)).unwrap_or(64);
        let size = f32::from(em);
        let em = u32::from(em);
        let (padding, row) = (em / 2, em * 3 / 2);
        let title: Arc<Run> = text.shape_sized(LEGEND_TITLE, Weight::Bold, size);
        let names: Vec<Arc<Run>> = entries
            .iter()
            .map(|entry| text.shape_sized(entry.label, Weight::Regular, size))
            .collect();
        let name_width = names
            .iter()
            .map(|run| ceil_pixels(run.ink.right))
            .max()
            .unwrap_or(0);
        let panel_width =
            (name_width + em + 3 * padding).max(ceil_pixels(title.ink.right) + 2 * padding);
        let rows = u32::try_from(entries.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        let panel_height = rows.saturating_mul(row) + 2 * padding;
        Self {
            entries,
            title,
            names,
            em,
            panel_width,
            panel_height,
        }
    }

    /// The smallest picture that holds the panel and its left and bottom margins.
    const fn needed(&self) -> [u32; 2] {
        let margin = self.em / 2;
        [self.panel_width + margin, self.panel_height + margin]
    }
}

fn typesetter() -> Result<Typesetter, String> {
    Typesetter::new().map_err(|error| format!("Could not draw the legend: {error}"))
}

fn fits([width, height]: [u32; 2], [wanted_width, wanted_height]: [u32; 2]) -> Result<(), String> {
    if width >= wanted_width && height >= wanted_height {
        return Ok(());
    }
    Err(format!(
        "The picture of {width} x {height} pixels is too small for the Optical Diagnostics \
         legend, which needs at least {wanted_width} x {wanted_height}. Choose a larger size or \
         leave the diagnostics out."
    ))
}

/// The smallest picture that holds the whole legend of `style` at the text size of a picture
/// of `size`, with or without the Brilliance energies.
///
/// # Errors
///
/// When the compiled-in font cannot be opened.
pub fn legend_minimum_size(
    size: [u32; 2],
    style: OpticalPresentation,
) -> Result<[u32; 2], String> {
    let mut text = typesetter()?;
    let [width, height] = Layout::new(&mut text, size, style, true).needed();
    let [other_width, other_height] = Layout::new(&mut text, size, style, false).needed();
    Ok([width.max(other_width), height.max(other_height)])
}

/// Refuses a picture that cannot hold the whole legend of `style`, before anything is traced.
///
/// # Errors
///
/// The sentence for the cutter, naming the size the legend needs; or when the compiled-in font
/// cannot be opened.
pub fn check_legend_fits(size: [u32; 2], style: OpticalPresentation) -> Result<(), String> {
    fits(size, legend_minimum_size(size, style)?)
}

/// Draws the legend of `style` onto a picture.
///
/// The picture is the `width` x `height` RGBA8 buffer `rgba` of color space `color_space`.
/// `energy_computed` is that of the maps drawn on the picture (see [`legend_entries`]).
///
/// # Errors
///
/// When the picture's buffer does not fit its size, the whole panel does not fit the picture
/// (the pixels are then unchanged), or the compiled-in font cannot be opened.
pub fn draw_legend(
    rgba: &mut [u8],
    [width, height]: [u32; 2],
    style: OpticalPresentation,
    color_space: ColorSpace,
    energy_computed: bool,
) -> Result<(), String> {
    let needed = width as usize * height as usize * 4;
    if rgba.len() != needed {
        return Err("The picture's size does not match its pixels.".to_owned());
    }
    let mut text = typesetter()?;
    let layout = Layout::new(&mut text, [width, height], style, energy_computed);
    fits([width, height], layout.needed())?;
    let Layout {
        entries,
        title,
        names,
        em,
        panel_width,
        panel_height,
    } = layout;
    let (padding, row) = (em / 2, em * 3 / 2);
    let mut panel = Panel::new(panel_width, panel_height);
    for (index, entry) in (1..).zip(&entries) {
        let top = padding + index * row + (row - em) / 2;
        panel.square((padding, top), em, entry.rgb);
    }
    let runs =
        std::iter::once((&title, padding)).chain(names.iter().map(|run| (run, em + 2 * padding)));
    let mut top = padding;
    for (run, left) in runs {
        // The capital letters are centred in the row.
        let baseline = f32::midpoint(row_edge(top), row_edge(top + row)) + run.cap_height / 2.0;
        text.draw(
            run,
            &mut panel.pixels,
            (panel.width, panel.height),
            (row_edge(left), baseline.round()),
            TEXT,
            None,
        );
        top += row;
    }
    if color_space != ColorSpace::Srgb {
        to_display_space(&mut panel.pixels, color_space);
    }
    blit(
        rgba,
        [width, height],
        &panel,
        (padding, height.saturating_sub(panel_height + padding)),
    );
    Ok(())
}

/// A panel coordinate as the typesetter takes it. A panel is a few hundred pixels.
fn row_edge(at: u32) -> f32 {
    f32::from(u16::try_from(at).unwrap_or(u16::MAX))
}

/// Copies `panel` onto the picture with its top left corner at `(left, top)`, cut to the
/// picture.
fn blit(rgba: &mut [u8], [width, height]: [u32; 2], panel: &Panel, (left, top): (u32, u32)) {
    let columns = panel.width.min(width.saturating_sub(left)) as usize * 4;
    let lines = panel.height.min(height.saturating_sub(top));
    for line in 0..lines {
        let from = line as usize * panel.width as usize * 4;
        let to = ((top + line) as usize * width as usize + left as usize) * 4;
        if let (Some(source), Some(target)) = (
            panel.pixels.get(from..from + columns),
            rgba.get_mut(to..to + columns),
        ) {
            target.copy_from_slice(source);
        }
    }
}
