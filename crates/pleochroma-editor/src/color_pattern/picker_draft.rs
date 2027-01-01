//! The color picker's typed fields: what a text means and whether the color may be used.
//!
//! A front end records every keystroke of the L, C, H and hex fields here. A text that does not
//! read stays in its field and blocks "Use Color": the color picked before is never taken in its
//! place. A text that reads and was not committed yet is used by [`PickerDrafts::resolve`].

use super::{
    colors::lch_to_rgb,
    lch::{PLANE_MAX_CHROMA, rgb_to_lch},
    model::f32_of,
};
use crate::loading::eval_number;

/// A typed field of the color picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerField {
    /// The lightness, L*.
    Lightness,
    /// The chroma, C*.
    Chroma,
    /// The hue in degrees.
    Hue,
    /// The hex color code.
    Hex,
}

impl PickerField {
    /// The fields in the order of their index.
    pub const ALL: [Self; 4] = [Self::Lightness, Self::Chroma, Self::Hue, Self::Hex];

    /// The field the window names `index` (0 L, 1 C, 2 H, 3 hex).
    #[must_use]
    pub fn from_index(index: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(index).ok()?).copied()
    }

    /// The position in [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Lightness => 0,
            Self::Chroma => 1,
            Self::Hue => 2,
            Self::Hex => 3,
        }
    }

    /// The sentence shown while the field's text does not read.
    const fn problem(self) -> &'static str {
        match self {
            Self::Lightness => "Lightness is not a number. Correct it to use a color.",
            Self::Chroma => "Chroma is not a number. Correct it to use a color.",
            Self::Hue => "Hue is not a number. Correct it to use a color.",
            Self::Hex => "Hex is not a color code. Type #RGB or #RRGGBB to use a color.",
        }
    }
}

/// What committing a field did.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Committed {
    /// Nothing typed, text that does not read (it stays), or text that repeats what is shown.
    Unchanged,
    /// One of L, C and H changed: the other fields keep their typed text.
    Component([f64; 3]),
    /// The hex field gave a whole new color: every typed text is superseded.
    Color([f64; 3]),
}

/// The typed texts that are not part of the picked color yet, one per [`PickerField`].
#[derive(Debug, Clone, Default)]
pub struct PickerDrafts([Option<String>; 4]);

impl PickerDrafts {
    /// The field's text is now `text`.
    pub fn edit(&mut self, field: PickerField, text: &str) {
        self.0[field.index()] = Some(text.to_owned());
    }

    /// Drops every typed text: the fields show the picked color again.
    pub fn discard(&mut self) {
        self.0 = Default::default();
    }

    /// Whether the field holds a text that does not read.
    #[must_use]
    pub fn is_invalid(&self, field: PickerField) -> bool {
        self.0[field.index()]
            .as_deref()
            .is_some_and(|text| typed(field, text, [0.0; 3]).is_none())
    }

    /// Why the color cannot be used now: the sentence of the first field that does not read.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        PickerField::ALL
            .into_iter()
            .find(|&field| self.is_invalid(field))
            .map(PickerField::problem)
    }

    /// Enter or a focus loss in `field`: its text, if it reads, becomes part of `lch`. A new
    /// lightness, chroma or hue also supersedes a typed hex text.
    pub fn commit(&mut self, field: PickerField, lch: [f64; 3]) -> Committed {
        let Some(next) = self.0[field.index()]
            .as_deref()
            .and_then(|text| typed(field, text, lch))
        else {
            return Committed::Unchanged;
        };
        self.0[field.index()] = None;
        if next.map(f64::to_bits) == lch.map(f64::to_bits) {
            Committed::Unchanged
        } else if field == PickerField::Hex {
            Committed::Color(next)
        } else {
            self.0[PickerField::Hex.index()] = None;
            Committed::Component(next)
        }
    }

    /// The color "Use Color" takes: `lch` with every typed text folded in; `None` while one of
    /// them does not read.
    #[must_use]
    pub fn resolve(&self, lch: [f64; 3]) -> Option<[f64; 3]> {
        PickerField::ALL.into_iter().try_fold(lch, |lch, field| {
            self.0[field.index()]
                .as_deref()
                .map_or(Some(lch), |text| typed(field, text, lch))
        })
    }
}

/// `lch` with the field's `text` folded in; `None` when the text does not read. A text that
/// repeats what the field shows leaves `lch` as it is.
fn typed(field: PickerField, text: &str, lch: [f64; 3]) -> Option<[f64; 3]> {
    if field == PickerField::Hex {
        let rgb = parse_hex(text)?;
        return Some(if lch_to_rgb(lch) == rgb {
            lch
        } else {
            clamped(rgb_to_lch(rgb))
        });
    }
    let value = eval_number(text, None)
        .ok()
        .filter(|value| value.is_finite())?;
    let mut next = lch;
    let shown = f64::from(f32_of(next[field.index()]).round());
    if (value - shown).abs() < 1e-9 {
        return Some(lch);
    }
    next[field.index()] = value;
    Some(clamped(next))
}

/// `lch` held inside the picker's ranges: lightness 0 to 100, chroma 0 to the plane's edge, hue
/// 0 up to 360.
#[must_use]
pub fn clamped(lch: [f64; 3]) -> [f64; 3] {
    let finite = |value: f64, fallback: f64| if value.is_finite() { value } else { fallback };
    [
        finite(lch[0], 50.0).clamp(0.0, 100.0),
        finite(lch[1], 0.0).clamp(0.0, PLANE_MAX_CHROMA),
        finite(lch[2], 0.0).rem_euclid(360.0),
    ]
}

/// The hex text of `lch` as the screen shows it ("#d6406f"): the color clamped into sRGB.
#[must_use]
pub fn hex_of(lch: [f64; 3]) -> String {
    let [red, green, blue] = lch_to_rgb(lch);
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// The color of hex text: six digits, or three, after at most one "#".
#[must_use]
pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    // A sign or a second "#" is no digit, although `from_str_radix` takes a "+".
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let value = |slice: &str| u8::from_str_radix(slice, 16).ok();
    match digits.len() {
        6 => Some([
            value(&digits[0..2])?,
            value(&digits[2..4])?,
            value(&digits[4..6])?,
        ]),
        3 => {
            let one = |at: usize| value(&digits[at..=at]).map(|nibble| nibble * 17);
            Some([one(0)?, one(1)?, one(2)?])
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_text_reads_with_or_without_the_hash_and_in_short_form() {
        assert_eq!(parse_hex("#d6406f"), Some([0xd6, 0x40, 0x6f]));
        assert_eq!(parse_hex(" D6406F "), Some([0xd6, 0x40, 0x6f]));
        assert_eq!(parse_hex("#fa0"), Some([0xff, 0xaa, 0x00]));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#gg0000"), None);
        assert_eq!(parse_hex(""), None);
        assert_eq!(parse_hex("#\u{e9}\u{e9}\u{e9}"), None);
    }

    /// Fails when every leading "#" is stripped, when a signed pair is read as a number, or
    /// when a non-ASCII text or a wrong length is taken for a color.
    #[test]
    fn only_hex_digits_after_one_hash_are_a_color() {
        let lch = [45.0, 55.0, 20.0];
        for bad in [
            "##fff",
            "##102030",
            "# fff",
            "+f+f+f",
            "ff+1aa",
            "#+1+2+3",
            "-fffff",
            "f\u{e9}f",
            "\u{e9}\u{e9}",
            "#",
            "#ff",
            "#ffff",
            "#fffffff",
        ] {
            assert_eq!(parse_hex(bad), None, "{bad:?}");
            let mut drafts = PickerDrafts::default();
            drafts.edit(PickerField::Hex, bad);
            assert_eq!(drafts.commit(PickerField::Hex, lch), Committed::Unchanged);
            assert!(drafts.is_invalid(PickerField::Hex), "{bad:?}");
            assert_eq!(drafts.resolve(lch), None, "{bad:?}");
            assert_eq!(drafts.problem(), Some(PickerField::Hex.problem()));
            drafts.edit(PickerField::Hex, "#fa0");
            assert!(!drafts.is_invalid(PickerField::Hex), "{bad:?}");
        }
        for (good, rgb) in [
            ("fa0", [255, 170, 0]),
            (" #Fa0 ", [255, 170, 0]),
            ("\t#D6406f\n", [0xd6, 0x40, 0x6f]),
            ("d6406F", [0xd6, 0x40, 0x6f]),
        ] {
            assert_eq!(parse_hex(good), Some(rgb), "{good:?}");
        }
    }

    #[test]
    fn the_hex_of_a_color_reads_back_as_the_same_color() {
        let lch = [55.0, 58.0, 354.0];
        let rgb = lch_to_rgb(lch);
        assert_eq!(parse_hex(&hex_of(lch)), Some(rgb));
    }

    #[test]
    fn the_picked_color_is_held_inside_the_ranges() {
        assert_eq!(
            clamped([120.0, 400.0, 725.0]),
            [100.0, PLANE_MAX_CHROMA, 5.0]
        );
        let broken = clamped([f64::NAN, -3.0, f64::INFINITY]);
        assert_eq!(broken, [50.0, 0.0, 0.0]);
    }

    /// A text that does not read blocks the color in every field, and stays
    /// typed through its own commit. Fails when the old color is taken in its place.
    #[test]
    fn a_text_that_does_not_read_blocks_the_color_and_stays_typed() {
        let lch = [45.0, 55.0, 20.0];
        for field in PickerField::ALL {
            for junk in ["junk", "", "nan", "inf", "#12"] {
                if field != PickerField::Hex && junk == "#12" {
                    continue;
                }
                let mut drafts = PickerDrafts::default();
                drafts.edit(field, junk);
                assert_eq!(drafts.commit(field, lch), Committed::Unchanged);
                assert!(drafts.is_invalid(field), "{field:?} {junk:?}");
                assert_eq!(drafts.resolve(lch), None, "{field:?} {junk:?}");
                assert!(drafts.problem().is_some(), "{field:?} {junk:?}");
                drafts.discard();
                assert_eq!(drafts.resolve(lch), Some(lch));
                assert_eq!(drafts.problem(), None);
            }
        }
    }

    /// Typed text that reads is part of the color without a commit, and a
    /// corrected text ends the block. Fails when "Use Color" takes only committed values.
    #[test]
    fn a_text_that_reads_is_used_and_a_correction_unblocks() {
        let lch = [45.0, 55.0, 20.0];
        let mut drafts = PickerDrafts::default();
        drafts.edit(PickerField::Lightness, "7x");
        assert_eq!(drafts.resolve(lch), None);
        drafts.edit(PickerField::Lightness, "70");
        assert_eq!(drafts.problem(), None);
        assert_eq!(drafts.resolve(lch), Some([70.0, 55.0, 20.0]));
        assert_eq!(
            drafts.commit(PickerField::Lightness, lch),
            Committed::Component([70.0, 55.0, 20.0])
        );
        drafts.edit(PickerField::Hue, "-10");
        assert_eq!(drafts.resolve(lch), Some([45.0, 55.0, 350.0]));
    }

    #[test]
    fn the_picker_reads_a_decimal_comma() {
        let lch = [45.0, 55.0, 20.0];
        let fields = [
            PickerField::Lightness,
            PickerField::Chroma,
            PickerField::Hue,
        ];
        for field in fields {
            for text in ["50,5", "50.5", " 50,5 ", "101/2"] {
                let mut drafts = PickerDrafts::default();
                drafts.edit(field, text);
                let mut next = lch;
                next[field.index()] = 50.5;
                assert!(!drafts.is_invalid(field), "{field:?} {text:?}");
                assert_eq!(drafts.resolve(lch), Some(next), "{field:?} {text:?}");
                assert_eq!(
                    drafts.commit(field, lch),
                    Committed::Component(next),
                    "{field:?} {text:?}"
                );
            }
            for text in ["junk", "", "nan", "inf", "50,", "50,5 + 0.5"] {
                let mut drafts = PickerDrafts::default();
                drafts.edit(field, text);
                assert!(drafts.is_invalid(field), "{field:?} {text:?}");
                assert_eq!(drafts.resolve(lch), None, "{field:?} {text:?}");
                assert_eq!(drafts.commit(field, lch), Committed::Unchanged);
                assert_eq!(drafts.problem(), Some(field.problem()));
            }
        }
        let mut drafts = PickerDrafts::default();
        drafts.edit(PickerField::Hue, "20,0");
        assert!(!drafts.is_invalid(PickerField::Hue));
        assert_eq!(drafts.commit(PickerField::Hue, lch), Committed::Unchanged);
        drafts.edit(PickerField::Lightness, "120,5");
        assert_eq!(drafts.resolve(lch), Some([100.0, 55.0, 20.0]));
    }

    /// A new component supersedes a typed hex text but keeps the other
    /// fields' text; a repeated value changes nothing.
    #[test]
    fn a_committed_component_supersedes_the_hex_text_only() {
        let lch = [45.4, 55.0, 20.0];
        let mut drafts = PickerDrafts::default();
        drafts.edit(PickerField::Lightness, "45");
        assert_eq!(
            drafts.commit(PickerField::Lightness, lch),
            Committed::Unchanged
        );
        drafts.edit(PickerField::Chroma, "junk");
        drafts.edit(PickerField::Hex, "zz");
        drafts.edit(PickerField::Lightness, "60");
        assert_eq!(
            drafts.commit(PickerField::Lightness, lch),
            Committed::Component([60.0, 55.0, 20.0])
        );
        assert!(drafts.is_invalid(PickerField::Chroma));
        assert!(!drafts.is_invalid(PickerField::Hex));
    }
}
