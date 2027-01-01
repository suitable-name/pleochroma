//! The pin of the Retarget proposals and the semantic checks behind it, which run on every
//! platform.

use super::*;

/// These three round brilliants each have five inclined non-girdle tiers. Every
/// destination has at least the source index, so the critical angle cannot increase.
/// All four crown policies must therefore leave both the angles and the stone alone.
const INCLINED: [usize; 5] = [0, 2, 4, 5, 6];

fn stationary_notes(source: f64, target: f64) -> [String; 4] {
    let delta = (1.0 / target).asin().to_degrees() - (1.0 / source).asin().to_degrees();
    let why = if target > source {
        "the critical angle gets smaller, so every pavilion facet has more margin than it had"
    } else {
        "the critical angle stays where it is"
    };
    [
        format!(
            "Retargeting from n_D {source:.4} to n_D {target:.4}: critical angle moves by {delta:+.3} deg."
        ),
        format!(
            "No angle has to move: {why}. The Shift changes the material only; Optimize looks for more brilliance."
        ),
        "Flat facets (the table and the culet) keep their angle: a retarget never tilts them."
            .to_string(),
        "Crown margins marked est. are rough estimates. Each follows one ray down through the \
         crown facet and onto the main pavilion facet on the same side of the stone, and nothing \
         else, so read it as a guide, not a measurement."
            .to_string(),
    ]
}

fn check_stationary_shift(
    design: &Design,
    source: f64,
    target: &pleochroma_editor::material_lookup::StoneMaterial,
    proposal: &retarget::RetargetProposal,
) -> Result<Edit, pleochroma_cut_core::meet_preservation::PreservationViolation> {
    use pleochroma::geometry::meet_solver::Block;
    use pleochroma_cut_core::Risk;

    assert_eq!(proposal.target.material(), Some(target));
    let n = target.n_d();
    assert_eq!(proposal.notes, stationary_notes(source, n));
    let critical = (1.0 / n).asin().to_degrees();
    let main = design.tiers[0].angle_deg.abs();
    assert_eq!(proposal.rows.len(), INCLINED.len());
    for (row, index) in proposal.rows.iter().zip(INCLINED) {
        let tier = &design.tiers[index];
        assert_eq!(row.tier_index, index);
        assert_eq!(row.name, tier.name);
        assert_eq!(
            row.old_angle.to_bits(),
            tier.angle_deg.to_bits(),
            "the proposal starts tier {} at another angle",
            tier.name
        );
        assert_eq!(
            row.new_angle.to_bits(),
            tier.angle_deg.to_bits(),
            "the Shift moved the angle of tier {}",
            tier.name
        );

        // Trace the table-up ray directly. For a crown entry Snell's law gives
        // the deflection toward the normal before the ray hits Pavilion Main.
        let angle = tier.angle_deg.abs();
        let incidence = if matches!(index, 0 | 2) {
            assert_eq!(row.block, Block::Pavilion);
            angle
        } else {
            assert_eq!(row.block, Block::Crown);
            let refracted = (angle.to_radians().sin() / n).asin().to_degrees();
            main + (angle - refracted)
        };
        let margin = incidence - critical;
        assert_eq!(
            row.margin_deg.to_bits(),
            margin.to_bits(),
            "the margin of tier {} is not the traced one",
            tier.name
        );
        // Even the shallowest main (38 degrees) clears the 1.74 target by over 2 degrees.
        assert!(margin > 2.0);
        assert_eq!(row.risk, Risk::Safe);
    }
    let edit = retarget::apply(design, proposal);
    assert!(
        matches!(&edit, Ok(Edit::Batch(changes)) if changes.is_empty()),
        "{edit:?}"
    );
    edit
}

/// The target as the dialog resolves it. Every pinned target names a material or types an
/// index, so the schedule index (the `0.0`) is never consulted.
fn resolved(
    selection: &MaterialSelection,
    customs: &[GemMaterial],
) -> pleochroma_editor::material_lookup::StoneMaterial {
    pleochroma_editor::retarget::view::resolved_material_from_selection(selection, customs, 0.0)
        .expect("every pinned target resolves")
}

/// The semantic checks of the retarget proposals (the stationary Shift of every crown policy,
/// the Optimize refusal of the anchored tiers) run on EVERY platform; only the comparison of the
/// dump's hashes needs a platform pin.
#[test]
fn retarget_output_is_pinned() {
    let customs = custom_materials();
    let targets = [
        MaterialSelection {
            name: Some("Sapphire".to_string()),
            specific_gravity_override: None,
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        },
        MaterialSelection {
            name: Some("My Garnet".to_string()),
            specific_gravity_override: None,
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        },
        MaterialSelection {
            name: None,
            specific_gravity_override: None,
            refractive_index_override: Some(2.0),
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        },
    ];
    let crowns = [
        // The default follows the pavilion; `fixed` pins the "crown stays" rule too.
        CrownShift::default(),
        CrownShift::fixed(),
        CrownShift {
            fraction: 0.5,
            ..CrownShift::fixed()
        },
        CrownShift {
            scale_by_ratio: true,
            ..CrownShift::fixed()
        },
    ];
    let mut got = Vec::new();
    let mut dumps = Vec::new();
    // Legacy schedule, constant-index custom garnet, then the explicit RI override.
    // The custom garnet's index comes from its f32 dispersion model
    // (`Cauchy { a: 1.74_f32 }`, read through `DispersionModel::evaluate`), so its f64 index is
    // the widened f32, not the f64 literal 1.74. The other two come from f64 fields.
    for (design, source) in fixtures().iter().zip([1.54_f64, f64::from(1.74_f32), 1.66]) {
        assert_eq!(
            design.effective_refractive_index_with(&customs).to_bits(),
            source.to_bits()
        );
        let mut dump = String::new();
        for target in &targets {
            let target = resolved(target, &customs);
            assert!(target.n_d() >= design.effective_refractive_index_with(&customs));
            for crown in crowns {
                let proposal =
                    retarget::build_proposal(design, &target, crown, RetargetMode::Shift, &customs)
                        .expect("an unchanged stone keeps all its meets");
                let edit = check_stationary_shift(design, source, &target, &proposal);
                let _ = writeln!(dump, "{proposal:?} {edit:?}");
            }
            let optimize = retarget::build_proposal(
                design,
                &target,
                CrownShift::default(),
                RetargetMode::Optimize(pleochroma_cut_core::OptimizeConfig::default()),
                &customs,
            );
            // The templates pin all five inclined tiers at their scale-reference masts.
            let expected = INCLINED.map(|index| {
                let tier = &design.tiers[index];
                assert!(matches!(tier.constraint, MeetConstraint::ScaleReference(_)));
                (index, tier.name.clone())
            });
            assert_eq!(
                optimize,
                Err(retarget::RetargetError::AnchoredTiers(expected.into()))
            );
            let _ = writeln!(dump, "{:?}", optimize.err());
        }
        let dump = without_zoning_field(&dump).to_string();
        got.push(fnv1a(dump.as_bytes()));
        dumps.push(dump);
    }
    // Each fixture's hash covers the Shift proposals with their applied designs, and the
    // Optimize error text. The guard note names a held angle as a magnitude, and a relation
    // note names its tiers by display name.
    // A platform with no recorded pin has run every semantic check above; only the byte-level
    // comparison is left to the platforms that have a pin.
    if let Some(pinned) = RETARGET_DUMP_HASHES.as_ref().filter(|_| PINNED_PLATFORM) {
        // A moved hash prints the dump it covers, as the other pins do.
        if pin_verdict(&got, Some(pinned.as_slice())).is_err() {
            for (index, dump) in dumps.iter().enumerate() {
                println!("PIN retarget: fixture {index} reads:\n{dump}");
            }
        }
        assert_eq!(pin_verdict(&got, Some(pinned.as_slice())), Ok(()));
    }
}

/// No platform the pin matrix names lacks its hashes, and no platform it leaves out claims
/// some.
#[test]
fn every_platform_marked_pinned_has_a_retarget_pin() {
    assert_eq!(RETARGET_DUMP_HASHES.is_some(), PINNED_PLATFORM);
}

/// The Sapphire target and the Shift proposal for `design`.
fn sapphire_proposal(
    design: &Design,
) -> (
    pleochroma_editor::material_lookup::StoneMaterial,
    retarget::RetargetProposal,
) {
    let customs = custom_materials();
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let target = resolved(&selection, &customs);
    let proposal = retarget::build_proposal(
        design,
        &target,
        CrownShift::default(),
        RetargetMode::Shift,
        &customs,
    )
    .expect("an unchanged stone keeps all its meets");
    (target, proposal)
}

/// The semantic check fails for a deliberately changed candidate, so the run on a platform
/// without a hash pin still discriminates. A proposal whose row moved an angle that the
/// stationary Shift must hold is refused.
#[test]
#[should_panic(expected = "the Shift moved the angle of tier")]
fn a_changed_retarget_candidate_breaks_the_semantic_check() {
    let design = &fixtures()[0];
    let (target, mut proposal) = sapphire_proposal(design);
    proposal.rows[0].new_angle += 0.5;
    let _ = check_stationary_shift(design, 1.54, &target, &proposal);
}

/// A change to the first row of a proposal, and the two pieces its message is made of.
struct RowChange {
    apply: fn(&mut retarget::RetargetProposal),
    pieces: [&'static str; 2],
}

#[test]
fn a_changed_old_angle_or_margin_is_named_too() {
    let design = &fixtures()[0];
    for change in [
        RowChange {
            apply: |proposal| proposal.rows[0].old_angle += 0.5,
            pieces: ["the proposal starts tier", "at another angle"],
        },
        RowChange {
            apply: |proposal| proposal.rows[0].margin_deg += 0.5,
            pieces: ["the margin of tier", "is not the traced one"],
        },
    ] {
        let (target, mut proposal) = sapphire_proposal(design);
        (change.apply)(&mut proposal);
        let text = panic_text(|| {
            let _ = check_stationary_shift(design, 1.54, &target, &proposal);
        });
        for piece in change.pieces {
            assert!(text.contains(piece), "{piece} in {text}");
        }
    }
}

#[test]
fn an_unchanged_retarget_candidate_passes_the_semantic_check() {
    let design = &fixtures()[0];
    let (target, proposal) = sapphire_proposal(design);
    let edit = check_stationary_shift(design, 1.54, &target, &proposal);
    assert!(
        matches!(&edit, Ok(Edit::Batch(changes)) if changes.is_empty()),
        "{edit:?}"
    );
}

/// Compares the computed hashes with the platform's pin; a platform with no pin is an `Err` that
/// prints the hashes it computed, and a mismatch prints both sides.
pub(super) fn pin_verdict(got: &[u64], pinned: Option<&[u64]>) -> Result<(), String> {
    match pinned {
        None => Err(format!(
            "no retarget pin is recorded on this platform; the computed hashes are {got:?}"
        )),
        Some(pinned) if pinned == got => Ok(()),
        Some(pinned) => Err(format!(
            "the retarget hashes are {got:?}, the pin is {pinned:?}"
        )),
    }
}

/// A platform without a retarget pin is a returned, typed failure that carries the
/// computed hashes, not a panic inside the lookup.
#[test]
fn a_platform_without_a_retarget_pin_reports_its_computed_hashes() {
    let message = pin_verdict(&[1, 2, 3], None).expect_err("no pin is a failure");
    assert!(
        message.contains("no retarget pin") && message.contains("[1, 2, 3]"),
        "{message}"
    );
    assert_eq!(pin_verdict(&[1, 2, 3], Some(&[1, 2, 3])), Ok(()));
    assert!(pin_verdict(&[1, 2, 3], Some(&[1, 2, 4])).is_err());
}

/// The dump with `GemMaterial`'s `zoning` field projected out.
///
/// The proposal's `target` holds a `StoneMaterial` and so a `GemMaterial`, whose derived `Debug` prints
/// `, zoning: None` for a material without zones (`inclusions` follows it). No other dumped type
/// has a field of that name. Removing exactly that text yields the pinned bytes. A material that
/// really carries zones prints `zoning: Some(..)`, stays in the dump and fails the comparison.
fn without_zoning_field(dump: &str) -> std::borrow::Cow<'_, str> {
    std::borrow::Cow::Owned(dump.replace(", zoning: None", ""))
}

/// The hashes of `retarget_output_is_pinned` (through [`without_zoning_field`]), one per
/// fixture (not per target).
///
/// The middle one is fixture 1 (template 1, girdle 6.5 mm, on the custom "My Garnet"). Dumped
/// materials end with `, inclusions: None }`, after [`without_zoning_field`] has run.
///
/// The values are those of x86_64 Linux with glibc, like [`SHEETS`]: the proposal angles and
/// the Optimize scoring go through the platform math library. Another platform skips the hash
/// comparison only; the semantic checks of the same test run there too.
///
/// What the test derives independently is asserted on every platform inside
/// [`retarget_output_is_pinned`]: each row's tier index, name, block, bitwise old and new angle
/// and margin (traced by Snell's law in the test), risk, the exact notes text, the resolved
/// target's index and identity, the empty applied edit and the exact `AnchoredTiers` refusal.
const RETARGET_DUMP_HASHES: Option<[u64; 3]> = if PINNED_PLATFORM {
    Some([
        15_018_674_130_188_254_358,
        1_504_838_696_671_992_586,
        8_371_760_845_098_164_742,
    ])
} else {
    None
};
