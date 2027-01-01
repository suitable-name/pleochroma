//! Font subsets for documents: the glyphs a document uses, as a small font file.

use std::collections::{BTreeMap, BTreeSet};

use font_types::Tag;
use read_fonts::{
    FontRef, TableProvider, tables::glyf::Glyph as OutlineKind, types::GlyphId as ReadGlyphId,
};
use skrifa::{
    MetadataProvider,
    instance::{LocationRef, Size},
};
use subsetter::GlyphRemapper;
use write_fonts::{FontBuilder, tables::cmap::Cmap, types::GlyphId};

use crate::{TextError, TextRenderer, Weight, numeric::round_i32};

/// A font file that holds only the glyphs a document uses.
///
/// The glyph ids are renumbered from zero in the order of [`Subset::glyphs`]; id 0 is always
/// the missing-glyph box of the font, so a character without a glyph still prints a box. A PDF
/// reader needs no more than `data`: with the Identity-H encoding the new glyph id is the CID.
/// A composite glyph (a letter built from a base and a mark) pulls its parts into the file; they
/// get ids after the requested glyphs and no entry in [`Subset::glyphs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Subset {
    /// The font file: TrueType outlines with the glyph, metric, header and name tables and no
    /// character map. Use [`Subset::web_face`] for a file that has one.
    pub data: Vec<u8>,
    /// The weight the subset was made from.
    pub weight: Weight,
    /// The pairs (glyph id in the full font, glyph id in `data`), ordered by the new id. The
    /// first pair is always (0, 0).
    pub glyphs: Vec<(u16, u16)>,
    /// The font units per em square of the font.
    pub units_per_em: u16,
    /// The advance of each glyph of `glyphs` in font units (the width table of a PDF), in the
    /// same order.
    pub advances: Vec<u16>,
    /// The box that holds every glyph of the full font (`xMin`, `yMin`, `xMax`, `yMax`), in font
    /// units: the `FontBBox` of a PDF font descriptor.
    pub bbox: [i16; 4],
    /// The ascent above the baseline in font units, positive.
    pub ascent: i16,
    /// The descent below the baseline in font units, negative as a PDF font descriptor states it.
    pub descent: i16,
    /// The height of the capital letters in font units.
    pub cap_height: i16,
}

/// The tables of the full font that a web face carries over unchanged. They include the layout
/// tables (`GDEF`, `GSUB`, `GPOS`), so a browser kerns, substitutes and positions marks exactly as
/// [`TextRenderer::shape`] does, and the tables a glyph outline refers to (`cvt `, `fpgm`,
/// `prep`). The `kern` table is not carried over: [`Subset::web_face`] builds it from the
/// shaper's pair advances.
const WEB_TABLES: [&[u8; 4]; 12] = [
    b"hhea", b"maxp", b"OS/2", b"hmtx", b"cvt ", b"fpgm", b"prep", b"name", b"gasp", b"GDEF",
    b"GSUB", b"GPOS",
];

/// The error of a font that cannot be read back for a web face.
fn face_error(what: &str, error: impl std::fmt::Display) -> TextError {
    TextError::Face(format!("{what}: {error}"))
}

impl Subset {
    /// The glyph id in `data` for the glyph `old` of the full font, `None` if it is not in the
    /// subset.
    #[must_use]
    pub fn new_id(&self, old: u16) -> Option<u16> {
        self.glyphs
            .iter()
            .find_map(|&(from, to)| (from == old).then_some(to))
    }

    /// A font file for a web page: the glyphs of the subset with a character map, the layout
    /// tables of the original font and a `kern` table, so a browser accepts it as a font face
    /// and draws the text the way [`TextRenderer::shape`] measured it (kerning, substitutions
    /// and mark positioning).
    ///
    /// The glyph ids are those of the full font, not the renumbered ones of [`Subset::data`]:
    /// the layout tables and the `kern` table name glyphs by id. The outlines of the glyphs of
    /// the subset (and the parts of its composite glyphs) are kept and every other glyph has an
    /// empty outline, so the file stays far smaller than the font; the layout tables are what
    /// make it larger than [`Subset::data`].
    ///
    /// `characters` pairs each character with its glyph id in the full font; a pair whose glyph
    /// is not in the subset is left out. The shaped glyphs also retain their
    /// Unicode mappings, so the browser can compose a base and its marks.
    ///
    /// The `kern` table is one horizontal format-0 subtable with an entry for every ordered pair
    /// of two characters the subset holds: the advance the shaper of `renderer` gives the pair
    /// minus the advances of the two characters alone, in font units; pairs without kerning are
    /// left out, and a subset without a kerned pair gets no `kern` table. `renderer` is the one
    /// the layout measures with, and its font of `self.weight` is the one the pairs are shaped
    /// over. The subtable states its byte length in a `u16`, so it holds at most 10,920 pairs; a
    /// face with more pairs keeps the first ones in glyph id order.
    ///
    /// # Errors
    ///
    /// [`TextError::Face`] if the font cannot be read or the tables cannot be assembled.
    pub fn web_face(
        &self,
        renderer: &mut TextRenderer,
        characters: &[(char, u16)],
    ) -> Result<Vec<u8>, TextError> {
        let font = FontRef::new(self.weight.font_data())
            .map_err(|error| face_error("the font cannot be read", error))?;
        let keep = kept_glyphs(&font, &self.glyphs)?;
        // Shaping can replace several input characters with a single glyph.
        // A browser needs the composed character in cmap to make the same
        // substitution. Only map the requested glyphs, not arbitrary parts
        // that are present solely to draw a composite outline.
        let shaped: BTreeSet<_> = self.glyphs.iter().map(|&(id, _)| id).collect();
        let composed = font.charmap().mappings().filter_map(|(code, glyph)| {
            let old = u16::try_from(glyph.to_u32()).ok()?;
            if old == 0 || !shaped.contains(&old) {
                return None;
            }
            Some((char::from_u32(code)?, GlyphId::new(u32::from(old))))
        });
        let mappings: Vec<(char, GlyphId)> = characters
            .iter()
            .filter(|&&(_, old)| keep.contains(&old))
            .map(|&(letter, old)| (letter, GlyphId::new(u32::from(old))))
            .chain(composed)
            .collect();
        let cmap = Cmap::from_mappings(mappings)
            .map_err(|error| TextError::Face(format!("the character map conflicts: {error:?}")))?;
        let (glyf, loca) = retained_outlines(&font, &keep)?;
        let mut builder = FontBuilder::new();
        builder
            .add_table(&cmap)
            .map_err(|error| TextError::Face(format!("the character map is invalid: {error}")))?;
        builder.add_raw(Tag::new(b"glyf"), glyf);
        builder.add_raw(Tag::new(b"loca"), loca);
        builder.add_raw(Tag::new(b"post"), names_free_post(&font)?);
        builder.add_raw(Tag::new(b"head"), long_loca_head(&font)?);
        for tag in WEB_TABLES {
            let tag = Tag::new(tag);
            if builder.contains(tag) {
                continue;
            }
            if let Some(table) = font.table_data(tag) {
                builder.add_raw(tag, table.as_bytes());
            }
        }
        let kerned: Vec<(char, u16)> = characters
            .iter()
            .copied()
            .filter(|&(_, old)| old != 0 && shaped.contains(&old))
            .collect();
        let kerning = pair_kerning(renderer, self.weight, &kerned);
        if !kerning.is_empty() {
            builder.add_raw(Tag::new(b"kern"), kern_table(&kerning));
        }
        Ok(builder.build())
    }
}

/// The kerning of the pairs of `characters` in `weight` as the shaper applies it, in font units:
/// for each ordered pair of two characters that each shape to their own glyph alone, the advance
/// of the pair minus the advances of the two characters alone. Pairs without kerning are left
/// out; a pair that shapes to a ligature or to other glyphs than its two own forms no pair. The
/// glyph ids are those of the full font, which are the ids of the web face, and the result is
/// sorted by glyph id pair, as the `kern` table requires.
fn pair_kerning(
    renderer: &mut TextRenderer,
    weight: Weight,
    characters: &[(char, u16)],
) -> Vec<(u16, u16, i16)> {
    let size = renderer.face(weight).units_per_em;
    let mut singles: Vec<(char, u16, f32)> = Vec::new();
    let mut seen: BTreeSet<u16> = BTreeSet::new();
    for &(letter, glyph) in characters {
        if glyph == 0 || !seen.insert(glyph) {
            continue;
        }
        let run = renderer.shape(&letter.to_string(), weight, size);
        if let [only] = run.glyphs.as_slice()
            && only.id == glyph
        {
            singles.push((letter, glyph, run.advance));
        }
    }
    let mut pairs: BTreeMap<(u16, u16), i16> = BTreeMap::new();
    for &(first, left, left_advance) in &singles {
        for &(second, right, right_advance) in &singles {
            let text: String = [first, second].into_iter().collect();
            let run = renderer.shape(&text, weight, size);
            let [first_glyph, second_glyph] = run.glyphs.as_slice() else {
                continue;
            };
            if first_glyph.id != left || second_glyph.id != right {
                continue;
            }
            let kern = round_i32(run.advance - left_advance - right_advance);
            let Ok(kern) = i16::try_from(kern) else {
                continue;
            };
            if kern != 0 {
                pairs.insert((left, right), kern);
            }
        }
    }
    pairs
        .into_iter()
        .map(|((left, right), value)| (left, right, value))
        .collect()
}

/// A `kern` table with one horizontal format-0 subtable holding `pairs`, which must be sorted
/// by glyph id pair and free of duplicate pairs.
///
/// The subtable states its byte length in a `u16`, so it holds at most 10,920 pairs; a longer
/// list keeps the first pairs in its order.
fn kern_table(pairs: &[(u16, u16, i16)]) -> Vec<u8> {
    /// The bytes of the kern header: version and table count.
    const KERN_HEADER: usize = 4;
    /// The bytes of a subtable before its pairs: version, length, coverage and the format-0
    /// search fields.
    const SUBTABLE_HEADER: usize = 14;
    /// The bytes of one pair: two glyph ids and the value.
    const PAIR: usize = 6;
    let max_pairs = (usize::from(u16::MAX) - SUBTABLE_HEADER) / PAIR;
    let pairs = &pairs[..pairs.len().min(max_pairs)];
    let length = u16::try_from(SUBTABLE_HEADER + PAIR * pairs.len()).unwrap_or(u16::MAX);
    let count = u16::try_from(pairs.len()).unwrap_or(0);
    let (search_range, entry_selector, range_shift) = kern_search_fields(pairs.len());
    let mut bytes = Vec::with_capacity(KERN_HEADER + usize::from(length));
    // The kern header: version 0 with one subtable.
    bytes.extend_from_slice(&0_u16.to_be_bytes());
    bytes.extend_from_slice(&1_u16.to_be_bytes());
    // The subtable header: version 0, the subtable length, horizontal kerning and format 0.
    bytes.extend_from_slice(&0_u16.to_be_bytes());
    bytes.extend_from_slice(&length.to_be_bytes());
    bytes.extend_from_slice(&1_u16.to_be_bytes());
    // The format-0 header: the pair count and the binary search fields.
    bytes.extend_from_slice(&count.to_be_bytes());
    bytes.extend_from_slice(&search_range.to_be_bytes());
    bytes.extend_from_slice(&entry_selector.to_be_bytes());
    bytes.extend_from_slice(&range_shift.to_be_bytes());
    for &(left, right, value) in pairs {
        bytes.extend_from_slice(&left.to_be_bytes());
        bytes.extend_from_slice(&right.to_be_bytes());
        bytes.extend_from_slice(&value.to_be_bytes());
    }
    bytes
}

/// The three binary search fields of a format-0 `kern` subtable holding `count` pairs: the
/// largest power of two not above `count`, times the bytes of a pair; the base-2 logarithm of
/// that power; and the bytes left over.
fn kern_search_fields(count: usize) -> (u16, u16, u16) {
    if count == 0 {
        return (0, 0, 0);
    }
    let bytes = count * 6;
    let mut range = 6_usize;
    let mut selector = 0_u16;
    while range * 2 <= bytes {
        range *= 2;
        selector += 1;
    }
    (
        u16::try_from(range).unwrap_or(0),
        selector,
        u16::try_from(bytes - range).unwrap_or(0),
    )
}

impl TextRenderer {
    /// The subset of `weight` that holds `glyphs` (ids in the full font) and the missing-glyph
    /// box, for embedding in a document. The ids may repeat and come in any order.
    ///
    /// # Errors
    ///
    /// [`TextError::Subset`] if a glyph id is not in the font or the font cannot be cut.
    pub fn subset(&self, weight: Weight, glyphs: &[u16]) -> Result<Subset, TextError> {
        let face = self.face(weight);
        let font = face.font();
        let glyph_count = font
            .maxp()
            .map_err(|error| TextError::Subset(format!("no glyph count: {error}")))?
            .num_glyphs();
        let mut remapper = GlyphRemapper::new();
        // Glyph 0 first, so the missing-glyph box keeps the id 0.
        remapper.remap(0);
        for &glyph in glyphs {
            if glyph >= glyph_count {
                return Err(TextError::Subset(format!(
                    "glyph {glyph} is not in the font ({glyph_count} glyphs)"
                )));
            }
            remapper.remap(glyph);
        }
        let data = subsetter::subset(weight.font_data(), 0, &remapper)
            .map_err(|error| TextError::Subset(format!("{error:?}")))?;
        let mut pairs: Vec<(u16, u16)> = std::iter::once(0)
            .chain(glyphs.iter().copied())
            .filter_map(|old| Some((old, remapper.get(old)?)))
            .collect();
        pairs.sort_by_key(|&(_, new)| new);
        pairs.dedup();
        let units_per_em = u16::try_from(round_i32(face.units_per_em)).unwrap_or(1000);
        let advances = pairs
            .iter()
            .map(|&(old, _)| {
                let units = round_i32(face.nominal_advance(old).unwrap_or(0.0));
                u16::try_from(units.max(0)).unwrap_or(u16::MAX)
            })
            .collect();
        let ascent = to_i16(face.ascent);
        let descent = to_i16(-face.descent);
        let bbox = font
            .metrics(Size::unscaled(), LocationRef::default())
            .bounds
            .map_or_else(
                || {
                    [
                        0,
                        descent,
                        i16::try_from(units_per_em).unwrap_or(i16::MAX),
                        ascent,
                    ]
                },
                |bounds| {
                    [
                        to_i16(bounds.x_min),
                        to_i16(bounds.y_min),
                        to_i16(bounds.x_max),
                        to_i16(bounds.y_max),
                    ]
                },
            );
        Ok(Subset {
            data,
            weight,
            glyphs: pairs,
            units_per_em,
            advances,
            bbox,
            ascent,
            descent,
            cap_height: to_i16(face.cap_height),
        })
    }
}

/// The glyphs whose outlines a web face keeps: the glyph 0, the glyphs of `requested` (pairs of
/// the full font's id and the subset's id) and every part of a composite glyph among them.
fn kept_glyphs(font: &FontRef<'_>, requested: &[(u16, u16)]) -> Result<BTreeSet<u16>, TextError> {
    let loca = font
        .loca(None)
        .map_err(|error| face_error("no glyph locations", error))?;
    let glyf = font
        .glyf()
        .map_err(|error| face_error("no glyph outlines", error))?;
    let mut keep: BTreeSet<u16> = requested.iter().map(|&(old, _)| old).collect();
    keep.insert(0);
    let mut pending: Vec<u16> = keep.iter().copied().collect();
    while let Some(id) = pending.pop() {
        let outline = loca
            .get_glyf(ReadGlyphId::new(u32::from(id)), &glyf)
            .map_err(|error| face_error("a glyph cannot be read", error))?;
        if let Some(OutlineKind::Composite(composite)) = outline {
            for component in composite.components() {
                let part = u16::try_from(component.glyph.to_u32())
                    .map_err(|error| face_error("a glyph part has no 16-bit number", error))?;
                if keep.insert(part) {
                    pending.push(part);
                }
            }
        }
    }
    Ok(keep)
}

/// The `glyf` and the long-format `loca` table of a font with the glyph numbering of `font`
/// where only the glyphs of `keep` have an outline.
fn retained_outlines(
    font: &FontRef<'_>,
    keep: &BTreeSet<u16>,
) -> Result<(Vec<u8>, Vec<u8>), TextError> {
    let loca = font
        .loca(None)
        .map_err(|error| face_error("no glyph locations", error))?;
    let table = font
        .table_data(Tag::new(b"glyf"))
        .ok_or_else(|| TextError::Face("the font has no glyph outlines".to_string()))?;
    let source = table.as_bytes();
    let count = usize::from(
        font.maxp()
            .map_err(|error| face_error("no glyph count", error))?
            .num_glyphs(),
    );
    let too_long = || TextError::Face("the glyph outlines are too long".to_string());
    let mut glyf: Vec<u8> = Vec::new();
    let mut offsets: Vec<u8> = Vec::with_capacity((count + 1) * 4);
    for id in 0..count {
        let start = u32::try_from(glyf.len()).map_err(|_| too_long())?;
        offsets.extend_from_slice(&start.to_be_bytes());
        let kept = u16::try_from(id).is_ok_and(|id| keep.contains(&id));
        if !kept {
            continue;
        }
        let (Some(from), Some(to)) = (loca.get_raw(id), loca.get_raw(id + 1)) else {
            return Err(TextError::Face(format!("glyph {id} has no location")));
        };
        let range = usize::try_from(from).map_err(|_| too_long())?
            ..usize::try_from(to).map_err(|_| too_long())?;
        let outline = source
            .get(range)
            .ok_or_else(|| TextError::Face(format!("glyph {id} lies outside the outlines")))?;
        glyf.extend_from_slice(outline);
        // Every outline starts on a four-byte boundary, as the font files do.
        while glyf.len() % 4 != 0 {
            glyf.push(0);
        }
    }
    let end = u32::try_from(glyf.len()).map_err(|_| too_long())?;
    offsets.extend_from_slice(&end.to_be_bytes());
    Ok((glyf, offsets))
}

/// The `head` table of `font` stating the long `loca` format, which [`retained_outlines`] writes.
fn long_loca_head(font: &FontRef<'_>) -> Result<Vec<u8>, TextError> {
    /// Where `indexToLocFormat` sits in the `head` table.
    const LOCA_FORMAT: std::ops::Range<usize> = 50..52;
    let mut head = font
        .table_data(Tag::new(b"head"))
        .ok_or_else(|| TextError::Face("the font has no head table".to_string()))?
        .as_bytes()
        .to_vec();
    let Some(format) = head.get_mut(LOCA_FORMAT) else {
        return Err(TextError::Face("the head table is too short".to_string()));
    };
    format.copy_from_slice(&1_i16.to_be_bytes());
    Ok(head)
}

/// The `post` table of `font` as version 3: the header alone, without the glyph names, which
/// a web face does not need and which take several kilobytes per hundred glyphs.
fn names_free_post(font: &FontRef<'_>) -> Result<Vec<u8>, TextError> {
    /// The size of the version 3 table: the header of every version.
    const HEADER: usize = 32;
    let table = font
        .table_data(Tag::new(b"post"))
        .ok_or_else(|| TextError::Face("the font has no post table".to_string()))?;
    let Some(header) = table.as_bytes().get(..HEADER) else {
        return Err(TextError::Face("the post table is too short".to_string()));
    };
    let mut post = header.to_vec();
    post[..4].copy_from_slice(&[0, 3, 0, 0]);
    Ok(post)
}

/// `value` rounded to a whole number and limited to the range of an `i16`.
fn to_i16(value: f32) -> i16 {
    let units = round_i32(value).clamp(i32::from(i16::MIN), i32::from(i16::MAX));
    i16::try_from(units).unwrap_or(0)
}

#[cfg(test)]
mod tests;
