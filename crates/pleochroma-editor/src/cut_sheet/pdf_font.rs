//! The text of the PDF sheet: the two weights of `pleochroma-text`, shaped for measuring and for
//! writing, and the glyphs the document uses.
//!
//! The sheet is drawn twice by [`super::pdf`]. In the first pass a [`Typesetter`] only measures
//! and records which glyphs each font shows; [`Typesetter::embed`] then cuts one font subset per
//! weight, and in the second pass the same calls write the glyph ids of the subsets. Measuring
//! and writing use the same shaped run, so a text ends where the layout computed it ends.

use super::error::SheetError;
use pdf_writer::{Content, Finish, Name, Str, TextStr};
use pleochroma_text::{CacheStats, Glyph, Run, Subset, TextError, TextRenderer, Weight};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ops::Range,
};

/// One of the sheet's two fonts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Font {
    /// Noto Sans Regular.
    Regular,
    /// Noto Sans Bold.
    Bold,
}

impl Font {
    /// Both fonts, in the order of their resource names.
    pub const ALL: [Self; 2] = [Self::Regular, Self::Bold];

    /// The font of `weight`.
    #[must_use]
    pub const fn of_weight(weight: Weight) -> Self {
        match weight {
            Weight::Regular => Self::Regular,
            Weight::Bold => Self::Bold,
        }
    }

    /// The weight of `pleochroma-text` this font is.
    #[must_use]
    pub const fn weight(self) -> Weight {
        match self {
            Self::Regular => Weight::Regular,
            Self::Bold => Weight::Bold,
        }
    }

    /// The position of the font in [`Font::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Regular => 0,
            Self::Bold => 1,
        }
    }

    /// The font's resource name on every page (`/F1`, `/F2`).
    #[must_use]
    pub const fn resource(self) -> &'static [u8] {
        match self {
            Self::Regular => b"F1",
            Self::Bold => b"F2",
        }
    }
}

/// The subsets of the two fonts, cut for the glyphs the sheet shows.
pub struct Embedded {
    /// The subset of each font, in the order of [`Font::ALL`].
    pub subsets: [Subset; 2],
    /// For each font: the glyph id in the full font to its id in the subset.
    new_ids: [HashMap<u16, u16>; 2],
    /// The text of each shown glyph by subset id for each font. Glyph zero, glyphs that
    /// represent different texts and glyphs used only in clusters without per-glyph text
    /// have no entry. Runs containing them carry their text as `ActualText`.
    pub texts: [BTreeMap<u16, String>; 2],
    /// For each font: the glyphs (id in the full font) that stood for different texts.
    ambiguous: [HashSet<u16>; 2],
}

/// What the first pass learned about one glyph of a font.
#[derive(Debug, Default)]
struct Usage {
    /// The text every place the glyph was shown for agreed on; `None` before the first place and
    /// for a glyph that only stood in clusters that have no one-to-one text.
    text: Option<String>,
    /// Two places gave different texts, so the glyph has no map entry.
    ambiguous: bool,
}

impl Usage {
    /// Notes that the glyph stood for `text` in one more place.
    fn agree(&mut self, text: &str) {
        match &self.text {
            None if !self.ambiguous => self.text = Some(text.to_string()),
            Some(known) if known != text => {
                self.text = None;
                self.ambiguous = true;
            }
            _ => {}
        }
    }
}

/// Measures text, records the glyphs it shows and, once the subsets are cut, writes it.
pub struct Typesetter {
    renderer: TextRenderer,
    /// For each font: the glyphs shown (id in the full font) and what the places they were shown
    /// in say they stand for: the cluster's whole text, its own character of a cluster with as
    /// many glyphs as characters, or nothing for a cluster with no per-glyph pairing.
    used: [BTreeMap<u16, Usage>; 2],
    /// Non-whitespace characters in clusters that use the missing-glyph box in either font.
    missing_characters: BTreeSet<char>,
    embedded: Option<Embedded>,
}

impl Typesetter {
    /// A typesetter that measures and records.
    ///
    /// # Errors
    ///
    /// [`SheetError::Font`] when a compiled-in font file cannot be read (the tests of
    /// `pleochroma-text` rule this out).
    pub fn new() -> Result<Self, SheetError> {
        Self::from_renderer(TextRenderer::new())
    }

    /// [`Typesetter::new`] with the result of opening the fonts given, so a test can hand in a
    /// failure the compiled-in files cannot give.
    ///
    /// # Errors
    ///
    /// [`SheetError::Font`] with the reason of `renderer`.
    pub fn from_renderer(renderer: Result<TextRenderer, TextError>) -> Result<Self, SheetError> {
        Ok(Self {
            renderer: renderer?,
            used: [BTreeMap::new(), BTreeMap::new()],
            missing_characters: BTreeSet::new(),
            embedded: None,
        })
    }

    /// The width of `text` in `font` at `size` points: the advance of its shaped run.
    pub fn width(&mut self, text: &str, font: Font, size: f32) -> f32 {
        self.renderer.shape(text, font.weight(), size).advance
    }

    /// The subsets of what has been shown so far; afterwards [`Typesetter::show`] writes glyph
    /// ids of the subsets.
    ///
    /// # Errors
    ///
    /// [`SheetError::Font`] when a subset cannot be cut.
    pub fn embed(mut self) -> Result<Self, SheetError> {
        let mut subsets = Vec::new();
        for font in Font::ALL {
            let ids: Vec<u16> = self.used[font.index()].keys().copied().collect();
            subsets.push(self.renderer.subset(font.weight(), &ids)?);
        }
        let Ok(subsets) = <[Subset; 2]>::try_from(subsets) else {
            return Err(SheetError::Font("the sheet has two fonts".to_string()));
        };
        let new_ids = std::array::from_fn(|index| {
            subsets[index]
                .glyphs
                .iter()
                .copied()
                .collect::<HashMap<_, _>>()
        });
        let texts = std::array::from_fn(|index| {
            let mut texts = BTreeMap::new();
            for (&old, usage) in &self.used[index] {
                if let (Some(&new), Some(text)) = (new_ids[index].get(&old), &usage.text)
                    && new != 0
                {
                    texts.insert(new, text.clone());
                }
            }
            texts
        });
        let ambiguous = std::array::from_fn(|index| {
            self.used[index]
                .iter()
                .filter(|(_, usage)| usage.ambiguous)
                .map(|(&old, _)| old)
                .collect()
        });
        self.embedded = Some(Embedded {
            subsets,
            new_ids,
            texts,
            ambiguous,
        });
        Ok(self)
    }

    /// Characters in clusters with a missing glyph, once each in Unicode order, omitting whitespace.
    #[must_use]
    pub fn missing_characters(&self) -> Vec<char> {
        self.missing_characters.iter().copied().collect()
    }

    /// The embedded fonts, after [`Typesetter::embed`].
    #[must_use]
    pub const fn embedded(&self) -> Option<&Embedded> {
        self.embedded.as_ref()
    }

    /// What the typesetter's renderer has done so far: how many runs it shaped (a cache hit
    /// does not count) and how many glyph bitmaps it rasterized.
    #[must_use]
    pub const fn stats(&self) -> CacheStats {
        self.renderer.stats()
    }

    /// `text` in `font` at `size` points with the pen starting at (`x`, `y`) on the baseline, `y`
    /// in PDF space (up). Before [`Typesetter::embed`] it records the glyphs and writes nothing.
    ///
    /// The glyphs are written as the shaped run positions them: kerning and mark offsets as
    /// adjustments of the pen, a vertical mark offset as the text rise.
    ///
    /// What each glyph stands for is recorded per cluster of the run (the glyphs that share a
    /// place in the text): a cluster of one glyph gives it the cluster's whole text, a cluster
    /// with as many glyphs as characters pairs them in order, and any other cluster has no
    /// per-glyph text. A run with such a cluster, a glyph that stood for different texts or a
    /// missing glyph carries the whole run's `ActualText`. The missing-glyph box (glyph zero)
    /// has no entry in the font's `ToUnicode` map, even if it stood for just one character.
    ///
    /// # Errors
    ///
    /// [`SheetError::Font`] when the fonts are cut and a glyph of `text` is not in the subset:
    /// the text was not shown in the first pass, and printing the missing-glyph box for it
    /// would hide the fault.
    pub fn show(
        &mut self,
        content: &mut Content,
        font: Font,
        size: f32,
        at: (f32, f32),
        text: &str,
    ) -> Result<(), SheetError> {
        let run = self.renderer.shape(text, font.weight(), size);
        self.show_run(content, font, at, text, &run)
    }

    /// [`Typesetter::show`] for a run that is already shaped from `text`: what the shaper gave
    /// is the only input, so a test can hand in runs built as data.
    ///
    /// # Errors
    ///
    /// As [`Typesetter::show`].
    pub(in crate::cut_sheet) fn show_run(
        &mut self,
        content: &mut Content,
        font: Font,
        at: (f32, f32),
        text: &str,
        run: &Run,
    ) -> Result<(), SheetError> {
        if run.is_empty() {
            return Ok(());
        }
        let clusters = clusters(text, &run.glyphs)?;
        if let Some(embedded) = &self.embedded {
            let ambiguous = &embedded.ambiguous[font.index()];
            let actual = clusters.iter().any(|cluster| {
                pairing(cluster).is_none()
                    || run.glyphs[cluster.glyphs.clone()]
                        .iter()
                        .any(|glyph| glyph.id == 0 || ambiguous.contains(&glyph.id))
            });
            let new_ids = &embedded.new_ids[font.index()];
            return write_run(content, font, run, new_ids, at, actual.then_some(text));
        }
        let used = &mut self.used[font.index()];
        for cluster in &clusters {
            let glyphs = &run.glyphs[cluster.glyphs.clone()];
            if glyphs.iter().any(|glyph| glyph.id == 0) {
                self.missing_characters
                    .extend(cluster.text.chars().filter(|ch| !ch.is_whitespace()));
            }
            let texts = pairing(cluster);
            for (place, glyph) in glyphs.iter().enumerate() {
                let usage = used.entry(glyph.id).or_default();
                if let Some(texts) = &texts {
                    usage.agree(&texts[place]);
                }
            }
        }
        Ok(())
    }
}

/// The glyphs of a run that share one place in the text, and the text of that place.
struct Cluster<'a> {
    /// The indices of the glyphs in the run.
    glyphs: Range<usize>,
    /// The characters from the cluster's offset to the next cluster's.
    text: &'a str,
}

/// The clusters of the run `glyphs` shaped from `text`, in order.
///
/// # Errors
///
/// [`SheetError::Font`] when a cluster offset of the run is not a place in `text` (past its end,
/// inside a character, or a cluster that ends before it starts): the `ToUnicode` map and the
/// `ActualText` would state a wrong text, so the run is refused instead of written.
fn clusters<'a>(text: &'a str, glyphs: &[Glyph]) -> Result<Vec<Cluster<'a>>, SheetError> {
    let offset = |cluster: u32| usize::try_from(cluster).map_err(|_| bad_cluster(text, cluster));
    let mut out = Vec::new();
    let mut start = 0;
    while start < glyphs.len() {
        let first = glyphs[start].cluster;
        let end = start
            + glyphs[start..]
                .iter()
                .take_while(|glyph| glyph.cluster == first)
                .count();
        let from = offset(first)?;
        let to = match glyphs.get(end) {
            Some(next) => offset(next.cluster)?,
            None => text.len(),
        };
        let Some(cluster_text) = text.get(from..to) else {
            return Err(bad_cluster(text, first));
        };
        out.push(Cluster {
            glyphs: start..end,
            text: cluster_text,
        });
        start = end;
    }
    Ok(out)
}

/// The error for a cluster offset of a run that does not fit `text`.
fn bad_cluster(text: &str, cluster: u32) -> SheetError {
    SheetError::Font(format!(
        "a glyph of the text {text:?} has the cluster offset {cluster}, which is not a place in it"
    ))
}

/// The text each glyph of `cluster` stands for, one entry per glyph, or `None` when the cluster
/// has no such pairing: one glyph stands for the cluster's whole text (a ligature, or a letter
/// the font built from a base and a mark), as many glyphs as characters pair in order (a base
/// letter and its mark), and any other number of glyphs cannot be told apart.
fn pairing(cluster: &Cluster<'_>) -> Option<Vec<String>> {
    let glyphs = cluster.glyphs.len();
    if cluster.text.is_empty() {
        None
    } else if glyphs == 1 {
        Some(vec![cluster.text.to_string()])
    } else if glyphs == cluster.text.chars().count() {
        Some(cluster.text.chars().map(String::from).collect())
    } else {
        None
    }
}

#[cfg(test)]
mod tests;

/// How far the pen may be from a glyph's place, in thousandths of an em, before the run writes
/// an adjustment.
const MIN_ADJUST: f32 = 0.5;

/// Writes `run` as one text object: the font, the pen start, and the glyph ids of the subset in
/// `TJ` arrays with the adjustments the shaper made. With `actual`, the glyphs are wrapped in a
/// marked-content span that states that text as their `ActualText`.
///
/// # Errors
///
/// [`SheetError::Font`] for a glyph that is not in the subset.
fn write_run(
    content: &mut Content,
    font: Font,
    run: &Run,
    new_ids: &HashMap<u16, u16>,
    (x, y): (f32, f32),
    actual: Option<&str>,
) -> Result<(), SheetError> {
    content.begin_text();
    content.set_font(Name(font.resource()), run.size);
    content.next_line(x, y);
    if let Some(text) = actual {
        let mut span = content.begin_marked_content_with_properties(Name(b"Span"));
        span.properties().actual_text(TextStr(text));
        span.finish();
    }
    // Where the pen is after the glyphs written so far, from the pen start, in the unit of the
    // size: every glyph advances it by its width in the font's width table.
    let mut pen = 0.0_f32;
    let mut rise = 0.0_f32;
    let glyphs = &run.glyphs;
    let mut start = 0;
    while start < glyphs.len() {
        let level = glyphs[start].y;
        let length = glyphs[start..]
            .iter()
            .take_while(|glyph| (glyph.y - level).abs() < f32::EPSILON)
            .count();
        let segment = &glyphs[start..start + length];
        if (rise + level).abs() >= f32::EPSILON {
            // `y` grows downward in a run, the text rise upward.
            content.set_rise(-level);
            rise = -level;
        }
        let mut positioned = content.show_positioned();
        let mut items = positioned.items();
        let mut bytes: Vec<u8> = Vec::new();
        for glyph in segment {
            let adjust = (pen - glyph.x) / run.size * 1000.0;
            if adjust.abs() >= MIN_ADJUST {
                if !bytes.is_empty() {
                    items.show(Str(&bytes));
                    bytes.clear();
                }
                items.adjust(adjust);
            }
            let Some(&id) = new_ids.get(&glyph.id) else {
                return Err(SheetError::Font(format!(
                    "glyph {} of {font:?} was not in the subsets cut for the sheet",
                    glyph.id
                )));
            };
            bytes.extend_from_slice(&id.to_be_bytes());
            pen = glyph.x + glyph.nominal_advance;
        }
        if !bytes.is_empty() {
            items.show(Str(&bytes));
        }
        items.finish();
        positioned.finish();
        start += length;
    }
    if rise.abs() >= f32::EPSILON {
        content.set_rise(0.0);
    }
    if actual.is_some() {
        content.end_marked_content();
    }
    content.end_text();
    Ok(())
}
