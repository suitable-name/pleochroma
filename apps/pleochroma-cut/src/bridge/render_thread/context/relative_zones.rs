//! The unit zones of the materials that scale with the stone, and the width the list of
//! materials is sized for.

use pleochroma::optics::zoning::ZonedAbsorption;
use pleochroma_vault::model::material::material_name_key;
use std::collections::BTreeMap;

/// The zones of the custom materials that scale with the stone, as those of a stone 1 mm wide.
#[derive(Debug, Clone, Default)]
pub struct RelativeZones {
    /// The unit zones by [`material_name_key`].
    unit: BTreeMap<String, ZonedAbsorption>,
    /// The width the list is sized for, mm; `None`: the list must be sized again.
    sized_for_mm: Option<f64>,
    /// The zones that could not be scaled, as (material, sentence), not told yet.
    problems: Vec<(String, String)>,
}

impl RelativeZones {
    /// Enters or removes the zones of the material `name`. `None` for a name without an entry
    /// changes nothing.
    pub fn set(&mut self, name: &str, unit: Option<ZonedAbsorption>) {
        let key = material_name_key(name);
        match unit {
            Some(unit) => {
                self.unit.insert(key, unit);
                self.sized_for_mm = None;
            }
            None => {
                if self.unit.remove(&key).is_some() {
                    self.sized_for_mm = None;
                }
            }
        }
    }

    /// The unit zones of the material `name`, `None` for a material that does not scale with
    /// the stone.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ZonedAbsorption> {
        self.unit.get(&material_name_key(name))
    }

    /// Takes a whole new set of unit zones, keyed by [`material_name_key`].
    pub fn replace_all(&mut self, unit: BTreeMap<String, ZonedAbsorption>) {
        self.unit = unit;
        self.sized_for_mm = None;
    }

    /// The unit zones of a new list `unit`, with those this list holds for the names in `kept`
    /// (the materials of the open design). A name that `unit` holds keeps the entry of `unit`.
    #[must_use]
    pub fn carried_into(
        &self,
        mut unit: BTreeMap<String, ZonedAbsorption>,
        kept: &[String],
    ) -> BTreeMap<String, ZonedAbsorption> {
        for name in kept {
            let key = material_name_key(name);
            if let Some(held) = self.unit.get(&key) {
                unit.entry(key).or_insert_with(|| held.clone());
            }
        }
        unit
    }

    /// Whether the list has to be sized for a stone `width_mm` wide.
    #[must_use]
    pub fn needs(&self, width_mm: f64) -> bool {
        self.sized_for_mm
            .is_none_or(|sized| (sized - width_mm).abs() > f64::EPSILON)
    }

    /// The unit zones by material key, in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &ZonedAbsorption)> {
        self.unit.iter().map(|(name, zones)| (name.as_str(), zones))
    }

    /// Notes that the list is sized for `width_mm` and takes the problems of that size. Those of
    /// the size before are dropped.
    pub fn sized(&mut self, width_mm: f64, problems: Vec<(String, String)>) {
        self.sized_for_mm = Some(width_mm);
        self.problems = problems;
    }

    /// The problems not told yet; they are handed out once.
    #[must_use]
    pub fn take_problems(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.problems)
    }
}

#[cfg(test)]
mod tests {
    use super::RelativeZones;
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        zoning::{ZoneAbsorption, ZonedAbsorption},
    };
    use std::collections::BTreeMap;

    fn zones(centre_nm: f32) -> ZonedAbsorption {
        ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
            AbsorptionBand::new(centre_nm, 40.0, 0.5),
        ])))
    }

    fn entries(held: &RelativeZones) -> Vec<(String, ZonedAbsorption)> {
        held.iter()
            .map(|(name, zones)| (name.to_owned(), zones.clone()))
            .collect()
    }

    #[test]
    fn the_unit_zones_ask_to_be_sized_again_after_every_change() {
        let z = zones(500.0);
        let mut held = RelativeZones::default();
        assert!(held.needs(7.0));
        held.sized(7.0, Vec::new());
        assert!(!held.needs(7.0));
        assert!(held.needs(7.5));

        held.set("Layered", Some(z.clone()));
        assert!(held.needs(7.0));
        held.sized(7.0, Vec::new());
        held.set("LAYERED", None);
        assert_eq!(entries(&held), [] as [(String, ZonedAbsorption); 0]);
        assert!(held.needs(7.0));

        held.sized(7.0, Vec::new());
        held.set("Gone", None);
        assert!(!held.needs(7.0), "a name without an entry changes nothing");

        held.replace_all(BTreeMap::from([("a".to_owned(), z.clone())]));
        assert!(held.needs(7.0));
        assert_eq!(entries(&held), [("a".to_owned(), z)]);

        let one = ("One".to_owned(), "first".to_owned());
        let two = ("Two".to_owned(), "second".to_owned());
        held.sized(7.0, vec![one]);
        held.sized(8.0, vec![two.clone()]);
        assert_eq!(held.take_problems(), [two]);
        assert_eq!(held.take_problems(), [] as [(String, String); 0]);
    }

    #[test]
    fn the_zones_of_the_open_designs_material_survive_a_reload_of_the_list() {
        let (own, old, new) = (zones(500.0), zones(550.0), zones(600.0));
        let mut held = RelativeZones::default();
        held.set("Melon (from design file)", Some(own.clone()));
        held.set("Layered", Some(old));
        assert_eq!(held.get("MELON (from design file)"), Some(&own));
        assert_eq!(held.get("Unknown"), None);
        let list = BTreeMap::from([("layered".to_owned(), new.clone())]);
        let kept = ["Melon (from design file)", "Layered", "Unknown"].map(str::to_owned);

        assert_eq!(
            held.carried_into(list.clone(), &kept),
            BTreeMap::from([
                ("layered".to_owned(), new),
                ("melon (from design file)".to_owned(), own),
            ])
        );
        assert_eq!(held.carried_into(list.clone(), &[]), list);
    }
}
