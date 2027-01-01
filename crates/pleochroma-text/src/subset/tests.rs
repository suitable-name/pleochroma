//! Checks of the font subset helpers that the public face does not reach directly.

use read_fonts::{
    FontData, FontRead as _,
    tables::kern::{Kern, Subtable, SubtableKind},
    types::GlyphId,
};

use super::kern_table;

/// A format-0 `kern` subtable states its length in a `u16`, so the table builder caps the pairs
/// at the most the field can hold: 10,920 pairs, the first ones in order, and the capped table
/// still parses as a `kern` table.
#[test]
fn the_kern_table_holds_the_most_pairs_the_format_can_state() {
    let pairs: Vec<(u16, u16, i16)> = (0..11_000_u32)
        .map(|index| {
            let left = u16::try_from(index / 200).expect("left glyph");
            let right = u16::try_from(index % 200).expect("right glyph");
            (left, right, -20)
        })
        .collect();
    let table = kern_table(&pairs);
    assert_eq!(table.len(), 18 + 10_920 * 6, "the subtable length fits u16");
    let kern = Kern::read(FontData::new(table.as_slice())).expect("the kern table parses");
    let subtables: Vec<_> = kern
        .subtables()
        .map(|subtable| subtable.expect("a kern subtable"))
        .collect();
    let [subtable] = subtables.as_slice() else {
        panic!("one kern subtable, found {}", subtables.len());
    };
    let Subtable::Ot(header) = subtable else {
        panic!("an OpenType kern subtable");
    };
    assert_eq!(usize::from(header.length()), 14 + 10_920 * 6);
    let SubtableKind::Format0(format0) = subtable.kind().expect("a format 0 subtable") else {
        panic!("a format 0 kern subtable");
    };
    assert_eq!(format0.n_pairs(), 10_920);
    assert_eq!(
        format0.kerning(GlyphId::new(54), GlyphId::new(119)),
        Some(-20)
    );
    assert_eq!(format0.kerning(GlyphId::new(54), GlyphId::new(120)), None);
}
