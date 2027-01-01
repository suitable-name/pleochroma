use super::super::text::{hover_text, summary_text};
use pleochroma::color::metrics::{OpticalImage, OpticalPixel};

fn map(scint_computed: bool) -> OpticalImage {
    let pixel = OpticalPixel {
        hits: 4,
        classes: [1, 1, 2, 0],
        scint_swing: if scint_computed { 0.2 } else { 0.0 },
        scint_poses: if scint_computed { 5 } else { 0 },
        // 4 hits: a quarter of the light returned through the stone, a twentieth as glare.
        energy_brilliance: 1.0,
        energy_glare: 0.2,
        ..OpticalPixel::default()
    };
    OpticalImage {
        width: 1,
        height: 1,
        samples: 4,
        fire_computed: false,
        scint_computed,
        energy_computed: true,
        origin: [0, 0],
        total: pixel,
        pixels: vec![pixel],
    }
}

#[test]
fn the_shares_line_is_unchanged_without_scintillation() {
    let text = summary_text(&map(false), false);
    assert_eq!(
        text,
        "Visible-Area Shares: W\u{a0}25.0% · E\u{a0}25.0% · B\u{a0}50.0% · Unknown\u{a0}0.0% \
         · Brilliance\u{a0}Energy\u{a0}25.0% · Glare\u{a0}Energy\u{a0}5.0%"
    );
    // Asked for but not computed: nothing is invented.
    assert_eq!(summary_text(&map(false), true), text);
    // Computed but the layer is off: not shown.
    assert_eq!(summary_text(&map(true), false), text);
}

/// A map without energies says so in the summary and in the hover read-out, and a
/// computed energy of zero stays a zero.
///
/// Fails when either line prints a percentage for a map without energies, or words a measured
/// zero as missing.
#[test]
fn energies_that_did_not_come_are_not_shown_as_zero() {
    let mut without = map(false);
    without.energy_computed = false;
    let summary = summary_text(&without, false);
    assert!(
        summary.ends_with(" · Energies\u{a0}Not\u{a0}Available"),
        "{summary}"
    );
    assert!(!summary.contains("Glare"), "{summary}");
    let hover = hover_text(&without, None, 0, 0.5, 0.5);
    assert!(hover.contains("| Energy Not Available |"), "{hover}");

    let mut zero = map(false);
    zero.total.energy_glare = 0.0;
    zero.pixels[0].energy_glare = 0.0;
    let summary = summary_text(&zero, false);
    assert!(
        summary.ends_with("Glare\u{a0}Energy\u{a0}0.0%"),
        "{summary}"
    );
    let hover = hover_text(&zero, None, 0, 0.5, 0.5);
    assert!(
        hover.contains("| Energy Brilliance 25.0% · Glare 0.0% |"),
        "{hover}"
    );
}

/// The line ends with the mean index of the computed pixels (one pixel with a swing of
/// 0.2), says nothing about the HUD, and names no figure where no pixel was computed.
#[test]
fn the_scintillation_figure_is_the_mean_of_the_computed_pixels() {
    let text = summary_text(&map(true), true);
    assert!(
        text.ends_with(" · Visible-Area Scintillation (Map) 20%"),
        "{text}"
    );
    assert!(!text.contains("HUD"), "{text}");
    assert!(text.starts_with("Visible-Area Shares:"), "{text}");

    let mut none = map(true);
    none.pixels[0].scint_poses = 0;
    let text = summary_text(&none, true);
    assert!(!text.contains("Scintillation"), "{text}");
}
