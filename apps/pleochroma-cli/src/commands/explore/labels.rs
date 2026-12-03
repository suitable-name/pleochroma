//! The words the `explore` reports use for the move types, the weaknesses, the gate's failures and
//! the guarded figures: a plain label for the text and a snake-case key for JSON and CSV.

use pleochroma_cut_core::explore::{
    GateFailureKind, GirdleState, GuardedFigure, MoveFamily, NotTried, Region, WeaknessKind,
    WeaknessValue,
};

/// The name of a move type, as the blueprint's table of moves words it.
pub(super) const fn family_label(family: MoveFamily) -> &'static str {
    match family {
        MoveFamily::Culet => "Culet facets",
        MoveFamily::Split => "Pavilion split",
        MoveFamily::Table => "Table size",
        MoveFamily::Star => "Star or upper crown tier",
        MoveFamily::Crown => "Crown height and angles",
        MoveFamily::Pavilion => "Pavilion depth and angles",
        MoveFamily::BreakFacets => "Break facets",
        MoveFamily::Girdle => "Girdle facets",
        MoveFamily::Merge => "Tier merge",
        MoveFamily::Remove => "Remove a weak tier",
        MoveFamily::Pair => "Angle and depth shift of one tier pair",
        MoveFamily::Turn => "Index turn",
    }
}

/// The plain name of a weakness.
pub(super) const fn weakness_label(kind: WeaknessKind) -> &'static str {
    match kind {
        WeaknessKind::ViewerReflection => "Viewer's reflection in the center",
        WeaknessKind::OneNoteCenter => "One-note center",
        WeaknessKind::Static => "Static pattern",
        WeaknessKind::CoarseCenter => "Coarse center",
        WeaknessKind::SmallTiltWindow => "Window opens at a small tilt",
        WeaknessKind::DarkPocket => "Dark pocket",
        WeaknessKind::LowContrast => "Low contrast",
        WeaknessKind::WeakFire => "Weak fire",
        WeaknessKind::WeakSparkle => "Weak sparkle",
        WeaknessKind::YieldOrDepth => "Low yield or awkward depth",
        WeaknessKind::Cuttability => "Cuttability",
        WeaknessKind::DarkCenter => "Dark center by depth",
    }
}

/// The part of the stone a weakness is about, in words.
pub(super) const fn region_word(region: Region) -> &'static str {
    match region {
        Region::Center => "center",
        Region::Mid => "mid ring",
        Region::Rim => "rim",
        Region::Face => "whole face",
    }
}

/// The JSON key of a measured value of a weakness.
pub(super) const fn value_key(value: WeaknessValue) -> &'static str {
    match value {
        WeaknessValue::CenterObserverPct => "center_observer_pct",
        WeaknessValue::FaceObserverPct => "face_observer_pct",
        WeaknessValue::CenterZoneEvenness => "center_zone_evenness",
        WeaknessValue::LargestZonePct => "largest_zone_pct",
        WeaknessValue::CenterDarkPct => "center_dark_pct",
        WeaknessValue::CenterStaticPct => "center_static_pct",
        WeaknessValue::FaceStaticPct => "face_static_pct",
        WeaknessValue::CenterGrainPct => "center_grain_pct",
        WeaknessValue::MidGrainPct => "mid_grain_pct",
        WeaknessValue::CenterVirtualFacets => "center_virtual_facets",
        WeaknessValue::TiltDegrees => "tilt_deg",
        WeaknessValue::SmallTiltWindowingPct => "small_tilt_windowing_pct",
        WeaknessValue::DarkPocketPct => "dark_pocket_pct",
        WeaknessValue::FaceContrast => "face_contrast",
        WeaknessValue::RegionContrast => "region_contrast",
        WeaknessValue::FireIndex => "fire_index",
        WeaknessValue::FireFloor => "fire_floor",
        WeaknessValue::FaceEdgePct => "face_edge_pct",
        WeaknessValue::FaceFlipPct => "face_flip_pct",
        WeaknessValue::YieldPct => "yield_pct",
        WeaknessValue::DepthPct => "depth_pct",
        WeaknessValue::SmallestFacetFraction => "smallest_facet_fraction",
        WeaknessValue::FacetCount => "facet_count",
        WeaknessValue::CenterLightness => "center_lightness",
        WeaknessValue::RimLightness => "rim_lightness",
        WeaknessValue::Measured => "measured",
        WeaknessValue::Limit => "limit",
    }
}

/// What a gate failure says, in words that follow "could not be cut: ".
pub(super) const fn gate_failure_label(kind: GateFailureKind) -> &'static str {
    match kind {
        GateFailureKind::Solve => "the design did not solve",
        GateFailureKind::NotClosed => "the stone did not close",
        GateFailureKind::MoreFloatingTiers => "more tiers without a meet point",
        GateFailureKind::GirdleNotLevel => "the girdle is not level",
        GateFailureKind::GirdleBandThinner => "the girdle band is thinner",
        GateFailureKind::GirdleThinnestPoint => "the girdle is too thin at its thinnest point",
        GateFailureKind::GirdleWallLost => "a girdle wall is lost",
        GateFailureKind::OutlineChanged => "the outline changed",
        GateFailureKind::UndersizedFacet => "a facet is too small to polish",
        GateFailureKind::VanishedFacet => "a facet vanished",
        GateFailureKind::OffGear => "an index is off the gear",
        GateFailureKind::IncompleteOrbit => "an index set is not a complete orbit",
        GateFailureKind::UnsafeAngle => "an angle is not safe",
        GateFailureKind::BelowCriticalAngle => {
            "a pavilion angle is too close to the critical angle"
        }
        GateFailureKind::OutOfOrder => "a meet names a tier cut later",
        GateFailureKind::Relations => "the relations do not settle",
        GateFailureKind::DuplicateName => "two tiers have the same name",
    }
}

/// The JSON key of a gate failure.
pub(super) const fn gate_failure_key(kind: GateFailureKind) -> &'static str {
    match kind {
        GateFailureKind::Solve => "solve",
        GateFailureKind::NotClosed => "not_closed",
        GateFailureKind::MoreFloatingTiers => "more_floating_tiers",
        GateFailureKind::GirdleNotLevel => "girdle_not_level",
        GateFailureKind::GirdleBandThinner => "girdle_band_thinner",
        GateFailureKind::GirdleThinnestPoint => "girdle_thinnest_point",
        GateFailureKind::GirdleWallLost => "girdle_wall_lost",
        GateFailureKind::OutlineChanged => "outline_changed",
        GateFailureKind::UndersizedFacet => "undersized_facet",
        GateFailureKind::VanishedFacet => "vanished_facet",
        GateFailureKind::OffGear => "off_gear",
        GateFailureKind::IncompleteOrbit => "incomplete_orbit",
        GateFailureKind::UnsafeAngle => "unsafe_angle",
        GateFailureKind::BelowCriticalAngle => "below_critical_angle",
        GateFailureKind::OutOfOrder => "out_of_order",
        GateFailureKind::Relations => "relations",
        GateFailureKind::DuplicateName => "duplicate_name",
    }
}

/// Why a move type was not tried, in words.
pub(super) const fn not_tried_text(reason: NotTried, family: MoveFamily) -> &'static str {
    match (reason, family) {
        (NotTried::OptionOff, MoveFamily::Girdle) => "not tried, Keep the Outline is on",
        (NotTried::OptionOff, _) => "not tried, an option of the run is off",
        (NotTried::NotRequested, _) => "not tried, not asked for with --moves or --block",
        (NotTried::NotApplicable, _) => "not tried, it does not apply to this design",
        (NotTried::OverBudget, _) => "not tried, over the limit of the run size",
    }
}

/// The JSON key of the reason a move type was not tried.
pub(super) const fn not_tried_key(reason: NotTried) -> &'static str {
    match reason {
        NotTried::OptionOff => "option_off",
        NotTried::NotRequested => "not_requested",
        NotTried::NotApplicable => "not_applicable",
        NotTried::OverBudget => "over_budget",
    }
}

/// The girdle reading of a path, as the badge words it ("none" for a design without a girdle).
pub(super) const fn girdle_word(girdle: GirdleState) -> &'static str {
    match girdle {
        GirdleState::None => "none",
        GirdleState::Level => "level",
        GirdleState::NotLevel => "not level",
    }
}

/// The name of a figure a path is guarded on.
pub(super) fn guarded_label(figure: GuardedFigure) -> String {
    match figure {
        GuardedFigure::TableUpBrilliance => "Table-up brilliance".to_string(),
        GuardedFigure::TableUpWindowing => "Table-up windowing".to_string(),
        GuardedFigure::RatedTiltBrilliance => "Rated tilt brilliance".to_string(),
        GuardedFigure::RatedTiltWindowing => "Rated tilt windowing".to_string(),
        GuardedFigure::OtherWeakness(kind) => {
            format!("{} ({})", weakness_label(kind), kind.code())
        }
        GuardedFigure::Yield => "Yield".to_string(),
        GuardedFigure::FacetCount => "Facet count".to_string(),
    }
}

/// The JSON key of a figure a path is guarded on.
pub(super) fn guarded_key(figure: GuardedFigure) -> String {
    match figure {
        GuardedFigure::TableUpBrilliance => "table_up_brilliance".to_string(),
        GuardedFigure::TableUpWindowing => "table_up_windowing".to_string(),
        GuardedFigure::RatedTiltBrilliance => "rated_tilt_brilliance".to_string(),
        GuardedFigure::RatedTiltWindowing => "rated_tilt_windowing".to_string(),
        GuardedFigure::OtherWeakness(kind) => {
            format!("weakness_{}", kind.code().to_ascii_lowercase())
        }
        GuardedFigure::Yield => "yield".to_string(),
        GuardedFigure::FacetCount => "facet_count".to_string(),
    }
}
