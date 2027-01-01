//! Library fixtures: real `.asc` designs stored in the profile's design library before a
//! scenario's app launches, so list, search, viewer and planner scenarios have something to show.
//!
//! The designs are stored by [`harness_support::seed_library_asc`], which runs the same steps as
//! the app's own import (parse, measure the proportions, `save_design`). [`seed_library`] stores
//! the cutter's own imports, [`seed_catalog`] designs of the wider catalog.

use super::{HarnessApp, Profile, SettingsSeed, Skip, pump, reach, waits::WORKER};
use crate::{
    BatchModel, LibraryModel,
    harness_effects::{library_listed, seed_source::SeedSource},
    harness_support,
};
use pleochroma_cut_core::{Design, templates::TEMPLATES};
use pleochroma_formats::asc::to_asc_string;
use pleochroma_vault::test_designs::{self, TestDesign};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::backend::wait_until_labeled;

/// One design to put in the harness library before launch.
pub struct FixtureDesign {
    /// The title the library list shows (the `.asc` file's first header line).
    pub title: &'static str,
    /// The file name the design is imported under (`local://<file_name>` is its key).
    pub file_name: &'static str,
    /// The `.asc` text.
    pub asc: String,
}

const PUBLISHED: [(TestDesign, &str, &str); 4] = [
    (
        TestDesign::RoundTrichecker12,
        "Round Trichecker-12",
        "trichecker12.asc",
    ),
    (TestDesign::ShahReplica, "Shah (Replica)", "shah.asc"),
    (TestDesign::LargeTexasStar, "Large Texas Star", "texasstar.asc"),
    (TestDesign::ForFun, "For Fun", "forfun.asc"),
];

/// The available published fixture designs. Use `library_designs` or `published_designs`.
#[must_use]
pub fn sample_designs() -> Vec<FixtureDesign> {
    located_designs(test_designs::asc).into_iter().flatten().collect()
}

/// At least two different designs, falling back to built-in templates.
#[must_use]
pub fn library_designs() -> Vec<FixtureDesign> {
    library_from(test_designs::asc)
}

/// All four published fixture designs.
///
/// # Errors
///
/// The names of the published designs unavailable on this machine.
pub fn published_designs() -> Result<Vec<FixtureDesign>, Skip> {
    published_from(test_designs::asc)
}

fn located_designs(lookup: impl Fn(TestDesign) -> Option<String>) -> [Option<FixtureDesign>; 4] {
    PUBLISHED.map(|(design, title, file_name)| {
        lookup(design).map(|asc| FixtureDesign { title, file_name, asc })
    })
}

fn library_from(lookup: impl Fn(TestDesign) -> Option<String>) -> Vec<FixtureDesign> {
    let found: Vec<_> = located_designs(lookup).into_iter().flatten().collect();
    if found.len() >= 2 {
        found
    } else {
        template_designs()
    }
}

fn published_from(lookup: impl Fn(TestDesign) -> Option<String>) -> Result<Vec<FixtureDesign>, Skip> {
    let found = located_designs(lookup);
    let sought: [_; PUBLISHED.len()] = std::array::from_fn(|index| {
        (PUBLISHED[index].1, found[index].is_some())
    });
    if let Some(skip) = Skip::for_missing(&sought) {
        return Err(skip);
    }
    Ok(found.into_iter().flatten().collect())
}

/// The first two built-in templates as `.asc` designs, each titled with its template's name.
///
/// # Panics
///
/// When a built-in template does not solve or cannot be written, which the harness reports.
#[must_use]
pub fn template_designs() -> Vec<FixtureDesign> {
    TEMPLATES
        .iter()
        .zip(["template_first.asc", "template_second.asc"])
        .map(|(spec, file_name)| {
            let design = Design::new(spec.preform.clone(), spec.schedule_meta(), spec.tiers());
            let mut schedule = design
                .to_asc_schedule()
                .unwrap_or_else(|error| panic!("template {} does not solve: {error}", spec.name));
            schedule.headers = vec![spec.name.to_owned()];
            let asc = to_asc_string(&schedule)
                .unwrap_or_else(|error| panic!("template {} is not written: {error}", spec.name));
            FixtureDesign {
                title: spec.name,
                file_name,
                asc,
            }
        })
        .collect()
}

/// Relaunches with the supplied designs, waits for them to appear in the library list and puts
/// the start-up offer for preview images away.
///
/// # Errors
///
/// An empty fixture set, a failed install or launch, an incomplete library listing, or an offer
/// that stays.
pub fn relaunch_on_designs(
    app: &mut HarnessApp,
    profile: &Profile,
    seed: &SettingsSeed,
    designs: &[FixtureDesign],
) -> Result<(), String> {
    relaunch_on_designs_with_offer(app, profile, seed, designs)?;
    decline_the_startup_offer(app)
}

/// Relaunches with the supplied designs and waits for the library to list them. Leaves the
/// start-up preview offer alone so a scenario can answer it through the dialog.
///
/// # Errors
///
/// An empty fixture set, a failed install or launch, or an incomplete library listing.
pub fn relaunch_on_designs_with_offer(
    app: &mut HarnessApp,
    profile: &Profile,
    seed: &SettingsSeed,
    designs: &[FixtureDesign],
) -> Result<(), String> {
    require_designs(designs)?;
    app.relaunch_with(profile, seed, |profile| seed_library(profile, designs))?;
    wait_for_library(app, designs.len())
}

/// Answers the start-up offer to make preview images with Not Now, when there is one.
///
/// A library without preview images gets the offer after the scan of the start. It covers the
/// window, so a scenario that acts on the window needs it gone.
pub(super) fn decline_the_startup_offer(app: &HarnessApp) -> Result<(), String> {
    reach("the start-up scan for preview images ends", WORKER, || {
        !harness_support::startup_preview_scan_pending()
    })?;
    let batch = app.ui().global::<BatchModel>();
    let shown = || batch.get_preview_visible() || batch.get_preview_confirming();
    if shown() {
        batch.invoke_preview_dismiss_offer();
    }
    reach("the preview offer is declined", WORKER, || !shown())
}

pub(super) fn require_designs(designs: &[FixtureDesign]) -> Result<(), String> {
    if designs.is_empty() {
        Err("no design to put in the library".into())
    } else {
        Ok(())
    }
}

fn listing_error(status: &str, shown: usize, wanted: usize) -> String {
    format!("the library list shows {shown} of {wanted} seeded design(s) after 20 s (status {status:?})")
}

pub(super) fn wait_for_library(app: &HarnessApp, wanted: usize) -> Result<(), String> {
    let library = app.ui().global::<LibraryModel>();
    let listed = || {
        library_listed(
            library.get_status_message().as_str(),
            library.get_diagram_list().row_count(),
            wanted,
        )
    };
    let wait = || wait_until_labeled("library-load", Duration::from_secs(10), listed);
    if !wait() {
        library.invoke_filters_changed();
        if !wait() {
            return Err(listing_error(
                library.get_status_message().as_str(),
                library.get_diagram_list().row_count(),
                wanted,
            ));
        }
    }
    // The next turn creates the list items after the model changes.
    pump(100);
    Ok(())
}

/// Writes `designs` into the profile's library database (the file
/// `harness_support::database_path()` resolves to) through the vault, as the app's own import
/// would store them. The app must not be running.
///
/// # Errors
///
/// The database path lies outside the profile, or the first design that fails to parse or save.
pub fn seed_library(profile: &Profile, designs: &[FixtureDesign]) -> Result<(), String> {
    seed_from(profile, designs, SeedSource::Own)
}

/// [`seed_library`] for designs of the wider catalog: a web address and the catalog source, as a
/// mirrored library has them. The app must not be running.
///
/// # Errors
///
/// The database path lies outside the profile, or the first design that fails to parse or save.
pub fn seed_catalog(profile: &Profile, designs: &[FixtureDesign]) -> Result<(), String> {
    seed_from(profile, designs, SeedSource::Catalog)
}

fn seed_from(
    profile: &Profile,
    designs: &[FixtureDesign],
    source: SeedSource,
) -> Result<(), String> {
    let database = harness_support::database_path();
    if !profile.contains(&database) {
        return Err(format!(
            "refusing to seed a library outside the profile: {}",
            database.display()
        ));
    }
    let files: Vec<(&str, &[u8])> = designs
        .iter()
        .map(|d| (d.file_name, d.asc.as_bytes()))
        .collect();
    harness_support::seed_library_asc(&files, source).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_library_gives_templates_or_a_named_skip() {
        for available in [0, 1, 2, 4] {
            let lookup = |design| {
                PUBLISHED[..available]
                    .iter()
                    .find(|(candidate, _, _)| *candidate == design)
                    .map(|(_, title, _)| format!("H {title}"))
            };
            let library = library_from(lookup);
            let files: Vec<_> = library.iter().map(|design| design.file_name).collect();
            if available < 2 {
                assert_eq!(files, ["template_first.asc", "template_second.asc"]);
                assert_ne!(library[0].title, library[1].title);
            } else {
                let found: Vec<_> = PUBLISHED[..available].iter().map(|&(_, _, file)| file).collect();
                assert_eq!(files, found);
                assert!(library.iter().all(|design| design.asc == format!("H {}", design.title)));
            }

            let published = published_from(lookup);
            if available == PUBLISHED.len() {
                let titles = published.map(|designs| designs.into_iter().map(|design| design.title).collect::<Vec<_>>());
                assert_eq!(titles, Ok(vec!["Round Trichecker-12", "Shah (Replica)", "Large Texas Star", "For Fun"]));
            } else {
                let missing = ["Round Trichecker-12", "Shah (Replica)", "Large Texas Star", "For Fun"];
                assert_eq!(published.err(), Some(Skip::MissingDesigns(missing[available..].to_vec())));
            }
        }
    }

    #[test]
    fn a_library_that_is_not_listed_is_named_with_its_rows_and_status() {
        assert_eq!(
            listing_error("Loading", 1, 2),
            "the library list shows 1 of 2 seeded design(s) after 20 s (status \"Loading\")"
        );
    }
}
