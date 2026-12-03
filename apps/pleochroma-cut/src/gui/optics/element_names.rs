//! Full names of the chemical elements, for labels that show a symbol with its name.
//!
//! The recipe of a physics color keys its items by element symbol (`"Cr"`); the lists of the
//! Gem Material Editor show the symbol with the name in parentheses after it.

/// Symbol and name of every element, in the order of the periodic table.
const ELEMENTS: &[(&str, &str)] = &[
    ("H", "Hydrogen"),
    ("He", "Helium"),
    ("Li", "Lithium"),
    ("Be", "Beryllium"),
    ("B", "Boron"),
    ("C", "Carbon"),
    ("N", "Nitrogen"),
    ("O", "Oxygen"),
    ("F", "Fluorine"),
    ("Ne", "Neon"),
    ("Na", "Sodium"),
    ("Mg", "Magnesium"),
    ("Al", "Aluminum"),
    ("Si", "Silicon"),
    ("P", "Phosphorus"),
    ("S", "Sulfur"),
    ("Cl", "Chlorine"),
    ("Ar", "Argon"),
    ("K", "Potassium"),
    ("Ca", "Calcium"),
    ("Sc", "Scandium"),
    ("Ti", "Titanium"),
    ("V", "Vanadium"),
    ("Cr", "Chromium"),
    ("Mn", "Manganese"),
    ("Fe", "Iron"),
    ("Co", "Cobalt"),
    ("Ni", "Nickel"),
    ("Cu", "Copper"),
    ("Zn", "Zinc"),
    ("Ga", "Gallium"),
    ("Ge", "Germanium"),
    ("As", "Arsenic"),
    ("Se", "Selenium"),
    ("Br", "Bromine"),
    ("Kr", "Krypton"),
    ("Rb", "Rubidium"),
    ("Sr", "Strontium"),
    ("Y", "Yttrium"),
    ("Zr", "Zirconium"),
    ("Nb", "Niobium"),
    ("Mo", "Molybdenum"),
    ("Tc", "Technetium"),
    ("Ru", "Ruthenium"),
    ("Rh", "Rhodium"),
    ("Pd", "Palladium"),
    ("Ag", "Silver"),
    ("Cd", "Cadmium"),
    ("In", "Indium"),
    ("Sn", "Tin"),
    ("Sb", "Antimony"),
    ("Te", "Tellurium"),
    ("I", "Iodine"),
    ("Xe", "Xenon"),
    ("Cs", "Cesium"),
    ("Ba", "Barium"),
    ("La", "Lanthanum"),
    ("Ce", "Cerium"),
    ("Pr", "Praseodymium"),
    ("Nd", "Neodymium"),
    ("Pm", "Promethium"),
    ("Sm", "Samarium"),
    ("Eu", "Europium"),
    ("Gd", "Gadolinium"),
    ("Tb", "Terbium"),
    ("Dy", "Dysprosium"),
    ("Ho", "Holmium"),
    ("Er", "Erbium"),
    ("Tm", "Thulium"),
    ("Yb", "Ytterbium"),
    ("Lu", "Lutetium"),
    ("Hf", "Hafnium"),
    ("Ta", "Tantalum"),
    ("W", "Tungsten"),
    ("Re", "Rhenium"),
    ("Os", "Osmium"),
    ("Ir", "Iridium"),
    ("Pt", "Platinum"),
    ("Au", "Gold"),
    ("Hg", "Mercury"),
    ("Tl", "Thallium"),
    ("Pb", "Lead"),
    ("Bi", "Bismuth"),
    ("Po", "Polonium"),
    ("At", "Astatine"),
    ("Rn", "Radon"),
    ("Fr", "Francium"),
    ("Ra", "Radium"),
    ("Ac", "Actinium"),
    ("Th", "Thorium"),
    ("Pa", "Protactinium"),
    ("U", "Uranium"),
    ("Np", "Neptunium"),
    ("Pu", "Plutonium"),
    ("Am", "Americium"),
    ("Cm", "Curium"),
    ("Bk", "Berkelium"),
    ("Cf", "Californium"),
    ("Es", "Einsteinium"),
    ("Fm", "Fermium"),
    ("Md", "Mendelevium"),
    ("No", "Nobelium"),
    ("Lr", "Lawrencium"),
    ("Rf", "Rutherfordium"),
    ("Db", "Dubnium"),
    ("Sg", "Seaborgium"),
    ("Bh", "Bohrium"),
    ("Hs", "Hassium"),
    ("Mt", "Meitnerium"),
    ("Ds", "Darmstadtium"),
    ("Rg", "Roentgenium"),
    ("Cn", "Copernicium"),
    ("Nh", "Nihonium"),
    ("Fl", "Flerovium"),
    ("Mc", "Moscovium"),
    ("Lv", "Livermorium"),
    ("Ts", "Tennessine"),
    ("Og", "Oganesson"),
];

/// The full name of the element with `symbol` (`"Cr"` gives `"Chromium"`).
///
/// `None` for anything that is no element symbol, an end-member id for one. Symbols are case
/// sensitive.
#[must_use]
pub fn element_name(symbol: &str) -> Option<&'static str> {
    ELEMENTS
        .iter()
        .find(|(known, _)| *known == symbol)
        .map(|(_, name)| *name)
}

/// The label of a recipe item: an element as its symbol with the full name in parentheses
/// (`"Cr (Chromium)"`), anything else as it is.
#[must_use]
pub fn item_label(id: &str) -> String {
    add_label(id, false)
}

/// [`item_label`] for the list of items to add, where a co-dopant says that it is one
/// (`"Mg (Magnesium, co-dopant)"`).
#[must_use]
pub fn add_label(id: &str, co_dopant: bool) -> String {
    match (element_name(id), co_dopant) {
        (Some(name), true) => format!("{id} ({name}, co-dopant)"),
        (Some(name), false) => format!("{id} ({name})"),
        (None, true) => format!("{id} (co-dopant)"),
        (None, false) => id.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::chromophore::ChromophoreCatalogue;

    #[test]
    fn an_element_is_labelled_with_its_full_name() {
        assert_eq!(element_name("Cr"), Some("Chromium"));
        assert_eq!(item_label("Cr"), "Cr (Chromium)");
        assert_eq!(item_label("Fe"), "Fe (Iron)");
        assert_eq!(add_label("Mg", false), "Mg (Magnesium)");
        assert_eq!(add_label("Mg", true), "Mg (Magnesium, co-dopant)");
        // What is no element symbol stays as it is.
        assert_eq!(element_name("almandine"), None);
        assert_eq!(item_label("almandine"), "almandine");
        assert_eq!(add_label("Xx", true), "Xx (co-dopant)");
        assert_eq!(element_name("cr"), None, "symbols are case sensitive");
    }

    #[test]
    fn the_table_holds_every_element_once() {
        assert_eq!(ELEMENTS.len(), 118);
        for (at, (symbol, name)) in ELEMENTS.iter().enumerate() {
            assert!(
                !name.is_empty() && (1..=2).contains(&symbol.len()),
                "{symbol}"
            );
            assert!(
                ELEMENTS[..at]
                    .iter()
                    .all(|(earlier, named)| earlier != symbol && named != name),
                "{symbol} is listed twice"
            );
        }
    }

    #[test]
    fn every_element_of_the_color_data_has_a_name() {
        let catalogue = ChromophoreCatalogue::global();
        for host in &catalogue.hosts {
            for id in catalogue.selectable_elements(&host.id) {
                if catalogue.end_member(&id).is_some() {
                    continue;
                }
                assert!(element_name(&id).is_some(), "{id} of {}", host.id);
            }
        }
    }
}
