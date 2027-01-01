//! The history, the meet constraints, the tier ids and targets and the meet picks of a design
//! in the text of a design file, and the SHA-256 helper of the attachments.

use super::*;

// --- `DesignFile::history` round-trips through TOML text ---

/// A [`HistoryTable`] attached via [`DesignFile::with_history`] must survive a
/// serialize/parse round trip untouched.
#[test]
fn history_table_round_trips_through_toml_text() {
    let native = sample_file().with_history(HistoryTable::new(vec![
        "Set material to Diamond".to_string(),
        "Remove tier C1".to_string(),
    ]));
    let parsed = read(&write(&native));
    assert_eq!(
        parsed.history.map(|h| h.entries),
        Some(vec![
            "Set material to Diamond".to_string(),
            "Remove tier C1".to_string(),
        ])
    );
}

/// An empty history must not grow a `[history]` table at all.
#[test]
fn an_empty_history_table_is_not_attached_at_all() {
    let native = sample_file().with_history(HistoryTable::new(Vec::new()));
    assert!(native.history.is_none());
}

// --- Every `NativeMeetConstraint` variant round-trips through TOML text with
// exact `f64` equality ---

/// Every [`NativeMeetConstraint`] variant must survive a serialize/parse round trip
/// as an EXACT `f64`, not just approximately equal.
///
/// In particular [`NativeMeetConstraint::ScaleReference`]'s `mast`, TOML's only
/// lossy-prone field here, must come back bit-for-bit identical, and
/// [`NativeMeetConstraint::MeetNamed`]'s name list must come back in the same order
/// with no name altered.
#[test]
fn every_native_meet_constraint_variant_round_trips_through_toml_text_exactly() {
    let mast = 0.123_456_789_012_345;
    let native = DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(Some("Diamond".to_string()), None, Some(1.62)),
        schedule(),
        Some(6.5),
        vec![
            tier("Existing", NativeMeetConstraint::MeetExisting),
            tier(
                "Named",
                NativeMeetConstraint::MeetNamed {
                    names: vec!["Crown Main".to_string(), "Star".to_string()],
                },
            ),
            tier("Scaled", NativeMeetConstraint::ScaleReference { mast }),
        ],
    );
    let parsed = read(&write(&native));

    assert_eq!(
        parsed.tiers[0].constraint,
        NativeMeetConstraint::MeetExisting
    );
    assert_eq!(
        parsed.tiers[1].constraint,
        NativeMeetConstraint::MeetNamed {
            names: vec!["Crown Main".to_string(), "Star".to_string()],
        }
    );
    match &parsed.tiers[2].constraint {
        NativeMeetConstraint::ScaleReference { mast: parsed_mast } => {
            assert_eq!(
                parsed_mast.to_bits(),
                mast.to_bits(),
                "mast must survive the round trip bit-for-bit, got {parsed_mast} vs {mast}"
            );
        }
        other => panic!("expected ScaleReference, got {other:?}"),
    }
    // The whole struct, not just the constraint field -- confirms nothing else on
    // the tier was disturbed by exercising every variant in one document.
    assert_eq!(native, parsed);
}

// --- Stable tier ids and authoring-level tier targets ---

/// A [`TierTable::tier_id`] attached via [`TierTable::with_tier_id`] must survive
/// a serialize/parse round trip untouched.
#[test]
fn tier_id_round_trips_through_toml_text() {
    let mut native = sample_file();
    native.tiers = vec![
        tier("A", NativeMeetConstraint::MeetExisting).with_tier_id(Some(0)),
        tier("B", NativeMeetConstraint::MeetExisting).with_tier_id(Some(1)),
    ];
    let parsed = read(&write(&native));
    assert_eq!(parsed.tiers[0].tier_id, Some(0));
    assert_eq!(parsed.tiers[1].tier_id, Some(1));
}

/// A file with no `tier_id` keys must still parse, with every tier's `tier_id` reading back
/// as `None`. Assigning ids on load is the loader's job (`pleochroma-cut-core::native`); this
/// crate only guarantees that such a file is not rejected and gets no invented id.
#[test]
fn a_fixture_without_tier_ids_still_parses_with_no_ids() {
    let extra = "\n[[tiers]]\nname = \"T2\"\n\
                 constraint = { kind = \"scale_reference\", mast = 0.5 }\n\
                 angle_deg = 0.0\nindices = []\n";
    let parsed = read(&hand_written(1, BLOCK_PREFORM, extra));
    assert_eq!(parsed.tiers.len(), 2);
    assert_eq!(parsed.tiers[0].tier_id, None);
    assert_eq!(parsed.tiers[1].tier_id, None);
    // The round trip must not silently invent one either.
    let reparsed = read(&write(&parsed));
    assert_eq!(reparsed.tiers[0].tier_id, None);
}

/// A [`NativeTierTarget`] attached via [`TierTable::with_target`] must survive a
/// serialize/parse round trip untouched, for all three variants.
#[test]
fn tier_target_round_trips_through_toml_text() {
    let mut native = sample_file();
    native.tiers = vec![
        tier("Pavilion Main", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::DepthMm { mm: 3.20 })),
        tier("Girdle", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::GirdleThicknessMm { mm: 0.25 })),
        tier("Table", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::TableWidthMm { mm: 4.10 })),
    ];
    let parsed = read(&write(&native));
    assert_eq!(
        parsed.tiers[0].target,
        Some(NativeTierTarget::DepthMm { mm: 3.20 })
    );
    assert_eq!(
        parsed.tiers[1].target,
        Some(NativeTierTarget::GirdleThicknessMm { mm: 0.25 })
    );
    assert_eq!(
        parsed.tiers[2].target,
        Some(NativeTierTarget::TableWidthMm { mm: 4.10 })
    );
}

/// The three kinds that need version 6 survive a serialize/parse round trip untouched.
#[test]
fn share_and_center_point_targets_round_trip_through_toml_text() {
    let mut native = sample_file();
    native.tiers = vec![
        tier("Girdle", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::GirdleThicknessRatio { ratio: 0.02 })),
        tier("Table", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::TableWidthRatio { ratio: 0.55 })),
        tier("Pavilion Main", NativeMeetConstraint::MeetExisting)
            .with_target(Some(NativeTierTarget::CenterPoint)),
    ];
    native.version = native.needed_version();
    let text = write(&native);
    assert!(text.contains("version = 6"), "{text}");
    let parsed = read(&text);
    assert_eq!(
        parsed.tiers[0].target,
        Some(NativeTierTarget::GirdleThicknessRatio { ratio: 0.02 })
    );
    assert_eq!(
        parsed.tiers[1].target,
        Some(NativeTierTarget::TableWidthRatio { ratio: 0.55 })
    );
    assert_eq!(parsed.tiers[2].target, Some(NativeTierTarget::CenterPoint));
}

// --- Meet picks ---

/// A [`TierTable::meet_pick`] survives a serialize/parse round trip, is written as one
/// `[[tiers.meet_pick]]` table per facet, and an older file
/// without the key reads as an empty pick.
#[test]
fn meet_pick_round_trips_through_toml_text() {
    let mut native = sample_file();
    native.tiers = vec![
        tier("P3", NativeMeetConstraint::MeetExisting)
            .with_tier_id(Some(3))
            .with_meet_pick(vec![
                MeetPickFacetTable::new(4, 12.0),
                MeetPickFacetTable::new(5, 18.0),
                MeetPickFacetTable::new(2, 12.0),
            ]),
        tier("P4", NativeMeetConstraint::MeetExisting).with_tier_id(Some(4)),
    ];
    native.version = native.needed_version();
    let text = write(&native);
    assert!(text.contains("tier = 4"), "{text}");
    assert_eq!(text.matches("[[tiers.meet_pick]]").count(), 3, "{text}");
    let parsed = read(&text);
    assert_eq!(parsed, native);
    assert_eq!(
        parsed.tiers[0].meet_pick,
        vec![
            MeetPickFacetTable::new(4, 12.0),
            MeetPickFacetTable::new(5, 18.0),
            MeetPickFacetTable::new(2, 12.0),
        ]
    );
    assert_eq!(parsed.tiers[1].meet_pick, [] as [MeetPickFacetTable; 0]);
    assert_eq!(write(&parsed), text);

    // A file written before the key existed reads as no pick.
    let old = read(&hand_written(4, BLOCK_PREFORM, ""));
    assert_eq!(old.tiers[0].meet_pick, [] as [MeetPickFacetTable; 0]);
}

/// A design without a pick serializes exactly as it did before the key existed.
#[test]
fn a_file_without_a_pick_serializes_without_the_key() {
    let text = write(&sample_file());
    assert!(!text.contains("meet_pick"));
    assert!(text.starts_with("format = \"pleochroma-design\"\nversion = 1\n"));
    assert_eq!(write(&read(&text)), text);
}

/// The SHA-256 helper the attachments use gives the known digest of the empty input
/// and of `abc` (lowercase hex).
#[test]
fn sha256_hex_matches_the_known_digests() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
