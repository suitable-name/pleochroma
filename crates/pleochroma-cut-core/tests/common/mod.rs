//! Helpers the frosting and surface integration tests share: one five-tier fixture design and the
//! native-file text helpers.

use pleochroma_cut_core::{
    Design, MaterialSelection, PreformSpec,
    native::{DesignExtras, design_to_string},
};

/// A five-tier round brilliant on a 16-tooth gear: girdle, two pavilion tiers, two crown tiers,
/// four facets each. Tier 1 is `-42` degrees at `0 4 8 12`, tier 2 is `-38` at `2 6 10 14`,
/// tier 3 is `32` at `0 4 8 12`, tier 4 is `40` at `2 6 10 14`.
pub fn fixture() -> Design {
    const ASC: &str = "GemCad 5.0\n\
         g 16 0.0\n\
         y 4 n\n\
         I 1.54\n\
         a 90.000000 1.00000000 0 4 8 12 G Set girdle thickness\n\
         a -42.000000 0.60000000 0 4 8 12 P1 Set stone size\n\
         a -38.000000 0.55000000 2 6 10 14 P2 Set stone size\n\
         a 32.000000 0.45000000 0 4 8 12 C1 Set stone size\n\
         a 40.000000 0.40000000 2 6 10 14 C2 Set stone size\n";
    let schedule = pleochroma_formats::asc::parse_asc(ASC).expect("fixture .asc must parse");
    let mut design = Design::from_asc_schedule(PreformSpec::block(2.0, 1.0, 2.0), &schedule);
    design.girdle_diameter_mm = Some(6.5);
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        refractive_index_override: Some(1.54),
        ..MaterialSelection::none()
    };
    design.ensure_tier_ids();
    design
}

/// The native `.psdd` text of `design`, with no printed proportions and no extras.
pub fn native_text(design: &Design) -> String {
    design_to_string(design, None, &DesignExtras::default()).expect("the design saves")
}

/// The `version` lines of a native file's text.
pub fn version_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| line.starts_with("version"))
        .collect()
}
