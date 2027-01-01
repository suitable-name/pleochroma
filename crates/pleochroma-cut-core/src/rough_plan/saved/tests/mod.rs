//! Tests of the plan file format: the round trip, the loader's refusals and cross-checks,
//! the version header, the limits, the names, the inclusions and the Crystal Axis tables. The
//! layouts come from [`super::fixtures`], where every figure follows from first principles.

mod axis;
mod checks;
mod header;
mod inclusions;
mod limits;
mod names;
mod refusals;
mod round_trip;
