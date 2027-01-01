//! The panel's tilt filter rows that are no filter.

use super::performance_filters;
use crate::PerformanceFilterRow;
use pleochroma_vault::model::performance::{
    PerformanceAggregate, PerformanceBound, PerformanceMetric,
};

fn filter_row(radius: f32, metric: i32, bound: i32, aggregate: i32) -> PerformanceFilterRow {
    PerformanceFilterRow {
        metric_index: metric,
        bound_index: bound,
        threshold_pct: 50.0,
        tilt_radius_deg: radius,
        aggregate_index: aggregate,
    }
}

#[test]
fn a_filter_row_that_cannot_be_used_is_counted() {
    let counted = |rows: Vec<PerformanceFilterRow>| {
        let (filters, ignored) = performance_filters(rows.into_iter());
        (filters.len(), ignored)
    };
    let good = filter_row(45.0, 0, 0, 0);
    let bad = filter_row(-1.0, 0, 0, 0);
    assert_eq!(counted(vec![good, bad.clone()]), (1, 1));
    assert_eq!(counted(Vec::new()), (0, 0));
    assert_eq!(counted(vec![bad.clone(), bad]), (0, 2));

    let rows = vec![
        filter_row(45.0, 0, 0, 0),
        filter_row(45.0, 1, 1, 1),
        filter_row(45.0, 2, 0, 1),
    ];
    let (filters, ignored) = performance_filters(rows.into_iter());
    assert_eq!(ignored, 0);
    let metrics: Vec<_> = filters.iter().map(|filter| filter.metric).collect();
    assert_eq!(
        metrics,
        [
            PerformanceMetric::Brilliance,
            PerformanceMetric::Extinction,
            PerformanceMetric::Windowing,
        ]
    );
    assert!(matches!(filters[0].bound, PerformanceBound::AtMost(_)));
    assert!(matches!(filters[1].bound, PerformanceBound::AtLeast(_)));
    assert!(matches!(filters[0].aggregate, PerformanceAggregate::Worst));
    assert!(matches!(filters[1].aggregate, PerformanceAggregate::Mean));
}
