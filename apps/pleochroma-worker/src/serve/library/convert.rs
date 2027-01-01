//! Wire conversions between `pleochroma_net::library`'s wire types and `pleochroma_vault`'s local
//! storage-layer types, in both directions.
//!
//! Request-side (`from_*`) validates and narrows a wire filter into the vault's own
//! [`RangeFilter`]/[`PerformanceFilter`]; response-side (`to_*`) builds a
//! [`DesignSummary`]/[`DesignRecord`] from a vault row, stamping in the summary's content-hash
//! `version` and the revision-token `design_version`/`version` via `super::version_hash`.

use pleochroma_net::{
    library::{
        AngleSettingWire, AttachedFileMeta, AttributeRangesWire, DesignRecord, DesignSummary,
        FrostedTierWire, LibraryResponse, PerformanceAggregateWire, PerformanceBoundWire,
        PerformanceFilterWire, PerformanceMetricWire, RangeFilterWire,
    },
    messages::ErrorMsg,
};
use pleochroma_vault::{
    db::sqlite::DesignSnapshot,
    model::{
        entry::DiagramListItem,
        filter::{AttributeRanges, RangeFilter},
        frosting::StoredTierFrosting,
        performance::{
            PerformanceAggregate, PerformanceBound, PerformanceFilter, PerformanceMetric,
        },
    },
};

use super::{
    LIBRARY_VALIDATION_ERROR_CODE,
    version_hash::{hash_summary, revision_token},
};

/// Maps a wire [`RangeFilterWire`] onto the local, storage-layer [`RangeFilter`].
///
/// `Err` carries the message of the ready-to-return [`LibraryResponse::Error`] -- this can only
/// fail on a
/// [`PerformanceFilterWire`] entry, via [`PerformanceFilter::new`], which validates
/// `tilt_radius_deg` into `0.0..=90.0` (the one place that knows what a valid radius
/// is). The specific out-of-range value is logged server-side but not echoed to the peer.
pub(super) fn from_range_wire(r: &RangeFilterWire) -> Result<RangeFilter, ErrorMsg> {
    let mut performance = Vec::with_capacity(r.performance.len());
    for wire_filter in &r.performance {
        performance.push(from_performance_filter_wire(wire_filter).map_err(|e| {
            tracing::warn!("library request rejected: {e:#}");
            ErrorMsg {
                code: LIBRARY_VALIDATION_ERROR_CODE,
                message: "invalid tilt-performance filter in search request".to_string(),
                // The library protocol has no request_id/epoch to be stale against.
                request_id: None,
            }
        })?);
    }

    Ok(RangeFilter {
        ri_min: r.ri_min,
        ri_max: r.ri_max,
        lw_min: r.lw_min,
        lw_max: r.lw_max,
        volume_min: r.volume_min,
        volume_max: r.volume_max,
        facets_min: r.facets_min,
        facets_max: r.facets_max,
        ri_tolerance: r.ri_tolerance,
        include_ignored: r.include_ignored,
        performance,
        has_concave: None,
    })
}

/// Maps one wire [`PerformanceFilterWire`] onto a local
/// `pleochroma_vault::model::performance::PerformanceFilter`, via
/// [`PerformanceFilter::new`] (see [`from_range_wire`] for where validation happens).
///
/// # Errors
///
/// Returns [`pleochroma_vault::model::performance::InvalidTiltRadius`] when
/// `wire.tilt_radius_deg` is outside `0.0..=90.0`.
fn from_performance_filter_wire(
    wire: &PerformanceFilterWire,
) -> Result<PerformanceFilter, pleochroma_vault::model::performance::InvalidTiltRadius> {
    let metric = match wire.metric {
        PerformanceMetricWire::Brilliance => PerformanceMetric::Brilliance,
        PerformanceMetricWire::Extinction => PerformanceMetric::Extinction,
        PerformanceMetricWire::Windowing => PerformanceMetric::Windowing,
    };
    let bound = match wire.bound {
        PerformanceBoundWire::AtMost(t) => PerformanceBound::AtMost(t),
        PerformanceBoundWire::AtLeast(t) => PerformanceBound::AtLeast(t),
    };
    let aggregate = match wire.aggregate {
        PerformanceAggregateWire::Worst => PerformanceAggregate::Worst,
        PerformanceAggregateWire::Mean => PerformanceAggregate::Mean,
    };
    PerformanceFilter::new(metric, bound, wire.tilt_radius_deg, aggregate)
}

const fn to_ranges_wire(r: &AttributeRanges) -> AttributeRangesWire {
    AttributeRangesWire {
        ri: r.ri,
        lw_ratio: r.lw_ratio,
        volume: r.volume,
        facets: r.facets,
    }
}

/// The filter options reply: [`LibraryResponse::IncompleteFilterOptions`], naming each value,
/// when `ranges` leaves stored values out.
pub(super) fn filter_options_reply(
    shapes: Vec<String>,
    gears: Vec<String>,
    ranges: &AttributeRanges,
) -> LibraryResponse {
    let wire = to_ranges_wire(ranges);
    if ranges.left_out.is_empty() {
        return LibraryResponse::FilterOptions {
            shapes,
            gears,
            ranges: wire,
        };
    }
    LibraryResponse::IncompleteFilterOptions {
        shapes,
        gears,
        ranges: wire,
        left_out: ranges.left_out.iter().map(ToString::to_string).collect(),
    }
}

/// The reply of one design: [`LibraryResponse::IncompleteDesign`], naming each row, when the
/// snapshot's record leaves damaged rows out, so no client takes it for the whole design.
pub(super) fn design_reply(snapshot: DesignSnapshot) -> LibraryResponse {
    let left_out: Vec<String> = snapshot
        .meta
        .damaged
        .iter()
        .map(ToString::to_string)
        .collect();
    let record = Box::new(to_record(snapshot));
    if left_out.is_empty() {
        LibraryResponse::Design(record)
    } else {
        LibraryResponse::IncompleteDesign { record, left_out }
    }
}

/// Builds the summary of one search row, taking the row by value (no field is cloned).
///
/// The list row carries the revision stamp and the concave tier count, read by the same
/// statement as the rest of the row, so [`DesignSummary::design_version`] (the revision token),
/// [`DesignSummary::concave_tiers`] and, last since it hashes the latter,
/// [`DesignSummary::version`] are filled here with no further query: a reply is one snapshot.
pub(super) fn to_summary(item: DiagramListItem) -> DesignSummary {
    let design_version = revision_token(&item.url, item.updated_at);
    let mut summary = DesignSummary {
        entry_id: item.id,
        title: item.title,
        url: item.url,
        design_id: item.design_id,
        shape: item.shape,
        index_gear: item.index_gear,
        facets_count: item.facets_count,
        designer_info: item.designer_info,
        lw_ratio: item.lw_ratio,
        refractive_index: item.refractive_index,
        volume: item.volume,
        competition_diagram: item.competition_diagram,
        ignored: item.ignored,
        version: [0u8; 32],
        design_version,
        concave_tiers: item.concave_tiers,
    };
    summary.version = hash_summary(&summary);
    summary
}

/// Builds the full record of one design from one [`DesignSnapshot`]: the record, its preview
/// material, its concave counts `(tiers, placements)` and the revision stamp the token is made
/// of were all read in one read transaction, so the token always belongs to the content it is
/// returned with.
///
/// Takes the snapshot by value: the caller drops it right after, so no field (the image BLOB
/// included) is cloned.
pub(super) fn to_record(snapshot: DesignSnapshot) -> DesignRecord {
    let DesignSnapshot {
        meta,
        updated_at,
        preview_material,
        concave_counts: (concave_tiers, concave_facets),
    } = snapshot;
    let version = revision_token(&meta.url, updated_at);
    let frosting = to_frosting_wire(&meta.frosting);
    let angle_settings = meta
        .angle_settings
        .into_iter()
        .map(|a| AngleSettingWire {
            order_index: a.order_index,
            facet: a.facet,
            angle: a.angle,
            index: a.index,
            notes: a.notes,
            tool_line: a.tool_line,
            tool: a.tool,
        })
        .collect();
    let attachments = meta
        .attached_files
        .into_iter()
        .map(|f| AttachedFileMeta {
            id: f.id,
            name: f.name,
            url: f.url,
            size: u64::try_from(f.size).unwrap_or(0),
        })
        .collect();

    DesignRecord {
        entry_id: meta.entry_id,
        title: meta.title,
        url: meta.url,
        design_id: meta.design_id,
        page_url: meta.page_url,
        diagram_image_name: meta.diagram_image_name,
        diagram_image_data: meta.diagram_image_data,
        competition_diagram: meta.competition_diagram,
        lw_ratio: meta.lw_ratio,
        refractive_index: meta.refractive_index,
        index_gear: meta.index_gear,
        volume: meta.volume,
        facets_count: meta.facets_count,
        shape: meta.shape,
        designer_info: meta.designer_info,
        angle_settings,
        attachments,
        preview_material,
        hw_ratio: meta.hw_ratio,
        tw_ratio: meta.tw_ratio,
        uw_ratio: meta.uw_ratio,
        pw_ratio: meta.pw_ratio,
        cw_ratio: meta.cw_ratio,
        symmetry_order: meta.symmetry_order,
        mirror_symmetry: meta.mirror_symmetry,
        designer: meta.designer,
        source_citation: meta.source_citation,
        pdf_file: meta.pdf_file,
        gem_file: meta.gem_file,
        shape_category: meta.shape_category,
        version,
        frosting,
        concave_tiers,
        concave_facets,
    }
}

/// The wire form of a design's stored frosting (tier position and facet slots; see
/// [`FrostedTierWire`]).
pub(super) fn to_frosting_wire(frosting: &[StoredTierFrosting]) -> Vec<FrostedTierWire> {
    frosting
        .iter()
        .map(|row| FrostedTierWire {
            tier: row.tier,
            facets: row.facets.clone(),
        })
        .collect()
}
