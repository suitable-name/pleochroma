//! Which metric overlays a tilt video draws, and how the choice is saved.

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, IgnoredAny, MapAccess, Visitor},
    ser::SerializeStruct,
};
use std::fmt;

/// One of the five overlays a tilt video can draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayMetric {
    /// The brilliance curve.
    Brilliance,
    /// The windowing curve.
    Windowing,
    /// The extinction curve.
    Extinction,
    /// The tilt brilliance read-out.
    TiltBrilliance,
    /// The angle read-out.
    Angle,
}

impl OverlayMetric {
    /// Every overlay, in the order the job file lists them.
    pub const ALL: [Self; 5] = [
        Self::Brilliance,
        Self::Windowing,
        Self::Extinction,
        Self::TiltBrilliance,
        Self::Angle,
    ];

    /// The key the job file uses for this overlay.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Brilliance => "brilliance",
            Self::Windowing => "windowing",
            Self::Extinction => "extinction",
            Self::TiltBrilliance => "tilt_brilliance",
            Self::Angle => "angle",
        }
    }

    const fn mask(self) -> u8 {
        match self {
            Self::Brilliance => 1,
            Self::Windowing => 2,
            Self::Extinction => 4,
            Self::TiltBrilliance => 8,
            Self::Angle => 16,
        }
    }
}

/// Which metric overlays a tilt video draws.
///
/// A set of [`OverlayMetric`]. In the job file it is an object with the five keys
/// `brilliance`, `windowing`, `extinction`, `tilt_brilliance` and `angle`, each a flag; a
/// missing key reads as off, and an unknown key is ignored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlaySelection {
    bits: u8,
}

impl OverlaySelection {
    /// The selection that holds exactly the overlays whose flag is on, in the order of
    /// [`OverlayMetric::ALL`].
    #[must_use]
    pub const fn from_flags(flags: [bool; 5]) -> Self {
        let mut bits = 0;
        let mut index = 0;
        while index < OverlayMetric::ALL.len() {
            if flags[index] {
                bits |= OverlayMetric::ALL[index].mask();
            }
            index += 1;
        }
        Self { bits }
    }

    /// The flag of each overlay, in the order of [`OverlayMetric::ALL`].
    #[must_use]
    pub const fn flags(self) -> [bool; 5] {
        let mut flags = [false; 5];
        let mut index = 0;
        while index < OverlayMetric::ALL.len() {
            flags[index] = self.contains(OverlayMetric::ALL[index]);
            index += 1;
        }
        flags
    }

    /// Whether `metric` is selected.
    #[must_use]
    pub const fn contains(self, metric: OverlayMetric) -> bool {
        self.bits & metric.mask() != 0
    }

    /// This selection with `metric` switched on or off.
    #[must_use]
    pub const fn with(self, metric: OverlayMetric, on: bool) -> Self {
        if on {
            Self {
                bits: self.bits | metric.mask(),
            }
        } else {
            Self {
                bits: self.bits & !metric.mask(),
            }
        }
    }

    /// How many overlays are selected.
    #[must_use]
    pub fn count(self) -> usize {
        OverlayMetric::ALL
            .into_iter()
            .filter(|metric| self.contains(*metric))
            .count()
    }
}

impl Serialize for OverlaySelection {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut object =
            serializer.serialize_struct("OverlaySelection", OverlayMetric::ALL.len())?;
        for metric in OverlayMetric::ALL {
            object.serialize_field(metric.key(), &self.contains(metric))?;
        }
        object.end()
    }
}

struct SelectionVisitor;

impl<'de> Visitor<'de> for SelectionVisitor {
    type Value = OverlaySelection;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an object of overlay flags")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<OverlaySelection, A::Error> {
        let mut seen = [None::<bool>; 5];
        while let Some(key) = map.next_key::<String>()? {
            let slot = OverlayMetric::ALL
                .iter()
                .position(|metric| metric.key() == key);
            match slot {
                Some(index) => {
                    if seen[index].replace(map.next_value()?).is_some() {
                        return Err(de::Error::duplicate_field(OverlayMetric::ALL[index].key()));
                    }
                }
                None => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(OverlaySelection::from_flags(
            seen.map(Option::unwrap_or_default),
        ))
    }
}

impl<'de> Deserialize<'de> for OverlaySelection {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        const KEYS: [&str; 5] = [
            "brilliance",
            "windowing",
            "extinction",
            "tilt_brilliance",
            "angle",
        ];
        deserializer.deserialize_struct("OverlaySelection", &KEYS, SelectionVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::{OverlayMetric, OverlaySelection};

    fn selection(mask: u8) -> OverlaySelection {
        OverlayMetric::ALL
            .into_iter()
            .enumerate()
            .fold(OverlaySelection::default(), |all, (index, metric)| {
                all.with(metric, (mask >> index) & 1 == 1)
            })
    }

    /// The text the saved format has always had: five flags in this order.
    fn old_text(flags: [bool; 5]) -> String {
        format!(
            "{{\"brilliance\":{},\"windowing\":{},\"extinction\":{},\"tilt_brilliance\":{},\"angle\":{}}}",
            flags[0], flags[1], flags[2], flags[3], flags[4]
        )
    }

    /// the five keys survive the set type, byte for byte, for all 32 combinations.
    #[test]
    fn all_thirty_two_selections_write_the_old_text_and_read_it_back() {
        for mask in 0..32_u8 {
            let chosen = selection(mask);
            let flags = chosen.flags();
            let text = serde_json::to_string(&chosen).unwrap();
            assert_eq!(text, old_text(flags), "mask {mask}");
            let back: OverlaySelection = serde_json::from_str(&text).unwrap();
            assert_eq!(back, chosen, "mask {mask}");
            assert_eq!(OverlaySelection::from_flags(flags), chosen);
            assert_eq!(chosen.count(), flags.iter().filter(|on| **on).count());
        }
    }

    #[test]
    fn a_missing_key_reads_as_off_and_an_unknown_key_is_ignored() {
        let back: OverlaySelection =
            serde_json::from_str(r#"{"angle":true,"added_later":[1,2],"extinction":true}"#)
                .unwrap();
        assert!(back.contains(OverlayMetric::Angle));
        assert!(back.contains(OverlayMetric::Extinction));
        assert_eq!(back.count(), 2);
        let none: OverlaySelection = serde_json::from_str("{}").unwrap();
        assert_eq!(none, OverlaySelection::default());
        assert!(
            serde_json::from_str::<OverlaySelection>(r#"{"angle":true,"angle":false}"#).is_err()
        );
        assert!(serde_json::from_str::<OverlaySelection>(r#"{"angle":"yes"}"#).is_err());
    }

    #[test]
    fn with_switches_one_overlay_without_touching_the_others() {
        let both = OverlaySelection::default()
            .with(OverlayMetric::Brilliance, true)
            .with(OverlayMetric::Angle, true);
        assert_eq!(both.flags(), [true, false, false, false, true]);
        let one = both.with(OverlayMetric::Brilliance, false);
        assert_eq!(one.flags(), [false, false, false, false, true]);
        assert_eq!(
            one.with(OverlayMetric::Angle, false),
            OverlaySelection::default()
        );
    }
}
