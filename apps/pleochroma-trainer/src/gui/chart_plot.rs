//! SVG path geometry for one visible chart. Source values remain in the history.

use std::{fmt::Write, num::NonZeroUsize};

pub(super) const VIEW_W: f64 = 1000.0;
const VIEW_H: f64 = 400.0;
const TICK: f64 = 6.0;

pub(super) type Sample = (usize, Option<f32>);

#[derive(Debug)]
pub(super) struct Plot {
    pub commands: String,
    pub reference: String,
    pub y_min: f64,
    pub y_max: f64,
    pub x_first: usize,
    pub x_last: usize,
    pub latest: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    order: usize,
    run: usize,
    x: usize,
    y: f32,
}

/// Four representatives per pixel column. Ties keep chronological order and duplicate
/// representatives are removed. A densely gapped pixel can contain more runs than it can
/// show; the retained runs remain disconnected and both extrema remain visible.
struct Column {
    first: Point,
    min: Point,
    max: Point,
    last: Point,
}

impl Column {
    const fn new(point: Point) -> Self {
        Self {
            first: point,
            min: point,
            max: point,
            last: point,
        }
    }

    fn extend(&mut self, point: Point) {
        if point.y < self.min.y {
            self.min = point;
        }
        if point.y > self.max.y {
            self.max = point;
        }
        self.last = point;
    }
}

fn collect_columns(
    points: impl Iterator<Item = Point>,
    first: usize,
    last: usize,
    columns: NonZeroUsize,
) -> Vec<Point> {
    let count = columns.get();
    let mut buckets: Vec<Option<Column>> = (0..count).map(|_| None).collect();
    let span = (last - first).max(1) as u128;
    for point in points {
        let index = (point.x - first) as u128 * (count - 1) as u128 / span;
        let column = &mut buckets[usize::try_from(index).expect("index fits column count")];
        match column {
            Some(column) => column.extend(point),
            None => *column = Some(Column::new(point)),
        }
    }
    let mut selected: Vec<_> = buckets
        .into_iter()
        .flatten()
        .flat_map(|column| [column.first, column.min, column.max, column.last])
        .collect();
    selected.sort_unstable_by_key(|point| point.order);
    selected.dedup_by_key(|point| point.order);
    selected
}

fn valid_points(
    samples: impl Iterator<Item = Sample>,
    dense_iterations: bool,
) -> impl Iterator<Item = Point> {
    let mut run = 0;
    let mut previous: Option<usize> = None;
    samples.enumerate().filter_map(move |(order, (x, y))| {
        let missing = dense_iterations && previous.is_some_and(|last| x < last || x - last > 1);
        if missing {
            run = order;
        }
        previous = Some(x);
        if let Some(y) = y.filter(|value| value.is_finite()) {
            Some(Point { order, run, x, y })
        } else {
            run = order + 1;
            None
        }
    })
}

struct Bounds {
    x_first: usize,
    x_last: usize,
    y_min: f64,
    y_max: f64,
    latest: f32,
}

impl Bounds {
    fn new(mut points: impl Iterator<Item = Point>, goal: Option<f32>) -> Option<Self> {
        let first = points.next()?;
        let mut x_first = first.x;
        let mut x_last = first.x;
        let mut y_min = first.y;
        let mut y_max = first.y;
        let mut latest = first.y;
        for point in points {
            x_first = x_first.min(point.x);
            x_last = x_last.max(point.x);
            y_min = y_min.min(point.y);
            y_max = y_max.max(point.y);
            latest = point.y;
        }
        if let Some(goal) = goal {
            y_min = y_min.min(goal);
            y_max = y_max.max(goal);
        }
        let (mut y_min, mut y_max) = (f64::from(y_min), f64::from(y_max));
        if y_max - y_min < 1e-9 {
            let pad = if y_min.abs() > 1e-6 {
                y_min.abs() * 0.1
            } else {
                1.0
            };
            y_min -= pad;
            y_max += pad;
        }
        Some(Self {
            x_first,
            x_last,
            y_min,
            y_max,
            latest,
        })
    }

    fn x(&self, x: usize) -> f64 {
        if self.x_first == self.x_last {
            VIEW_W / 2.0
        } else {
            (x - self.x_first) as f64 / (self.x_last - self.x_first) as f64 * VIEW_W
        }
    }

    fn y(&self, y: f32) -> f64 {
        VIEW_H * (1.0 - (f64::from(y) - self.y_min) / (self.y_max - self.y_min))
    }
}

/// Scales the visible slice, including any finite goal in the y range. The source iterator
/// can be traversed twice without copying the measurements. Passing no column limit is used
/// as the full-series control in tests.
pub(super) fn plot<I: Iterator<Item = Sample>>(
    samples: impl Fn() -> I,
    goal: Option<f32>,
    step: bool,
    dense_iterations: bool,
    columns: Option<NonZeroUsize>,
) -> Option<Plot> {
    let goal = goal.filter(|v| v.is_finite());
    let bounds = Bounds::new(valid_points(samples(), dense_iterations), goal)?;
    let points = valid_points(samples(), dense_iterations);
    let selected = match columns {
        Some(columns) => collect_columns(points, bounds.x_first, bounds.x_last, columns),
        None => points.collect(),
    };
    let tick = columns.map_or(TICK, |columns| TICK.min(VIEW_W / columns.get() as f64));
    let commands = to_path(&selected, &bounds, tick, step);
    let reference = goal.map_or_else(String::new, |goal| {
        let y = bounds.y(goal);
        format!("M 0 {y:.1} L {VIEW_W:.0} {y:.1}")
    });
    Some(Plot {
        commands,
        reference,
        x_first: bounds.x_first,
        x_last: bounds.x_last,
        y_min: bounds.y_min,
        y_max: bounds.y_max,
        latest: bounds.latest,
    })
}

fn to_path(points: &[Point], bounds: &Bounds, tick: f64, step: bool) -> String {
    let mut path = String::new();
    for run in points.chunk_by(|a, b| a.run == b.run) {
        if !path.is_empty() {
            path.push(' ');
        }
        match run {
            [] => {}
            [point] => {
                let x = bounds.x(point.x);
                let y = bounds.y(point.y);
                let _ = write!(path, "M {:.1} {y:.1} L {:.1} {y:.1}", x - tick, x + tick);
            }
            [point, rest @ ..] => {
                let mut previous_y = bounds.y(point.y);
                let _ = write!(path, "M {:.1} {previous_y:.1}", bounds.x(point.x));
                for point in rest {
                    let x = bounds.x(point.x);
                    if step {
                        let _ = write!(path, " L {x:.1} {previous_y:.1}");
                    }
                    previous_y = bounds.y(point.y);
                    let _ = write!(path, " L {x:.1} {previous_y:.1}");
                }
            }
        }
    }
    path
}
