//! The evidence ledger machine: every obligation of a source board against a test that can run.
//!
//! A ledger is a test target of one crate. It keeps a hierarchy, an inventory of scenarios and
//! mapping records as data files, and audits them here against the tree. `README.md` beside
//! this file describes the shared formats; a ledger's own README says what is particular to it.
//!
//! - [`files`] reads the data files of a ledger.
//! - [`inventory`] reads the hierarchy and the scenario manifest.
//! - [`records`] audits the mapping records against the manifest and the [`Sources`].
//! - [`runs`] joins the reviewed records with run records for sign-off.
//! - [`coverage`] reads the `coverage` rows of those run records from an lcov report.
//!
//! A clean source audit is not a pass; only the run records can show one.

pub mod coverage;
pub mod files;
pub mod inventory;
pub(crate) mod items;
pub(crate) mod lex;
pub mod records;
pub mod runs;
mod source;

#[cfg(test)]
mod defects;
#[cfg(test)]
mod extension_tests;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod run_defects;

pub use items::Build;
pub use source::{Sources, Target, Test};
