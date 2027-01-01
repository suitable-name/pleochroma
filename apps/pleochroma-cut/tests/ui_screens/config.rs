//! What a screenshot run is told through the environment, read once before the throw-away
//! profile moves the working directory and redirects the user variables.

use crate::support::{
    SettingsSeed,
    library_source::{ENV_LIBRARY, LibrarySource, configured_source},
    remote_seed::{RemoteSeed, remote_from_env},
};
use pleochroma_cut::harness_privacy as privacy;
use pleochroma_cut_test_support::capture_verification::Verification;
use std::{fs, path::PathBuf, time::Duration};

/// Environment variable that overrides the output folder (default: the workspace `assets`).
pub const ENV_OUT: &str = "PLEOCHROMA_SCREENS_OUT";
/// Environment variable that, set to `1`, takes the pictures to look at instead of the assets.
pub const ENV_LOOK: &str = "PLEOCHROMA_SCREENS_LOOK";
/// Environment variable that sets the sample count a live render must reach before a shot.
pub const ENV_SPP: &str = "PLEOCHROMA_SCREENS_SPP";
/// Environment variable that sets how many seconds long work may stand still before the shot is
/// refused.
pub const ENV_TIMEOUT: &str = "PLEOCHROMA_SCREENS_RENDER_TIMEOUT";
/// The live render's sample count when [`ENV_SPP`] is not set: four times the app's own
/// default of 256, so the published shots carry no visible noise.
pub const DEFAULT_SPP: u32 = 1024;
/// How many seconds long work may stand still before the shot is refused, when [`ENV_TIMEOUT`]
/// is not set.
pub const DEFAULT_RENDER_TIMEOUT_SECS: u64 = 120;
/// Environment variable naming a `settings.toml` whose `[settings.remote]` the live renders
/// use (the owner's own settings file; it is read once and never written).
pub const ENV_REMOTE: &str = "PLEOCHROMA_SCREENS_REMOTE";
/// The shots that render on this computer even with [`ENV_REMOTE`] set: they show the remote
/// choices themselves (the Compute card, the export dialogs' remote pills, the Remote
/// Coordinator dialog with its placeholder endpoint), which keep their local-only look.
const LOCAL_ONLY_SHOTS: [&str; 5] = [
    "parameters_render",
    "design_render",
    "emerald_export_settings_4k",
    "tilt_performance_export",
    "remote_coordinator",
];

/// The message of the abort when no library database is configured.
pub const MISSING_LIBRARY: &str = "set PLEOCHROMA_HARNESS_LIBRARY to the facet_diagrams.sqlite \
                                   to photograph (a snapshot is taken into the throw-away \
                                   profile; the file itself is opened read-only for it and \
                                   never written)";

/// Everything the shots need from the environment.
pub struct Config {
    /// The reserved proof directory and exact shot selection of an explicit run.
    pub verification: Option<Verification>,
    /// Whether an ordinary run takes the pictures to look at ([`ENV_LOOK`]).
    pub look: bool,
    /// The folder the PNG files are written to (canonical).
    pub out_dir: PathBuf,
    /// Why [`Config::out_dir`] cannot be used (it could not be created or resolved); a run with
    /// this set ends before the first shot.
    pub out_error: Option<String>,
    /// How the run's log names [`Config::out_dir`].
    pub shown_out: String,
    /// The sample count a live render must reach before it is photographed.
    pub spp: u32,
    /// How many seconds long work may stand still before the shot is refused.
    pub render_timeout: Duration,
    /// The database to photograph, `None` when [`ENV_LIBRARY`] is unset or not a file.
    pub library: Option<PathBuf>,
    /// A note about [`ENV_LIBRARY`] when it was set but unusable.
    pub library_note: Option<String>,
    /// Lower-case texts a shot must not show.
    pub private_words: Vec<String>,
    /// The remote the live renders use, `None` when [`ENV_REMOTE`] is unset or unusable.
    pub remote: Option<RemoteSeed>,
    /// What the run says about [`ENV_REMOTE`]: the remote in use, or why it is not.
    pub remote_note: Option<String>,
}

impl Config {
    /// Reads the environment. Call it before `Harness::run`, which moves the working
    /// directory and redirects `USERNAME`, `USERPROFILE` and the temp folder.
    #[must_use]
    pub fn from_env(verification: Option<Verification>) -> Self {
        let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
            .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from);
        let look = verification.is_none() && std::env::var_os(ENV_LOOK).is_some_and(|value| value == "1");
        let workspace = manifest.join("..").join("..");
        let (out_dir, out_error) = verification.as_ref().map_or_else(
            || ordinary_output(&workspace, look),
            |proof| (proof.dir().to_path_buf(), None),
        );
        // Canonical like `out_dir`, so that the one can be found below the other.
        let shown_out = pleochroma_cut_test_support::screens_gate::shown_folder(
            &out_dir,
            &fs::canonicalize(&workspace).unwrap_or(workspace),
            ENV_OUT,
        );
        let spp = std::env::var(ENV_SPP)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
            .filter(|value| *value > 0)
            .map_or(DEFAULT_SPP, crate::support::samples::effective_spp);
        let seconds = std::env::var(ENV_TIMEOUT)
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(DEFAULT_RENDER_TIMEOUT_SECS);
        let (source, source_note) = configured_source();
        let library = match source {
            LibrarySource::Database(path) => Some(path),
            LibrarySource::Fixtures => None,
        };
        let library_note = source_note.or_else(|| {
            library
                .is_none()
                .then(|| format!("{ENV_LIBRARY} is not set"))
        });
        let mut private_words = crate::support::privacy::owner_words("pleochroma-ui-screens");
        let (remote, remote_note) = if verification.is_some() {
            (None, None)
        } else {
            configured_remote(&mut private_words)
        };
        Self {
            verification,
            look,
            out_dir,
            out_error,
            shown_out,
            spp,
            render_timeout: Duration::from_secs(seconds),
            library,
            library_note,
            private_words,
            remote,
            remote_note,
        }
    }

    /// The settings file the shot `name` starts from: the existing install, plus the remote
    /// when one is configured and the shot is not one of [`LOCAL_ONLY_SHOTS`].
    #[must_use]
    pub fn seed_for(&self, name: &str) -> SettingsSeed {
        RemoteSeed::seed_for(self.remote.as_ref(), LOCAL_ONLY_SHOTS.contains(&name))
    }

    /// The finding for a `text` shown in `place` ("the main window") when it holds a private
    /// fragment: it names the place only, never the fragment or the text.
    #[must_use]
    pub fn private_finding(&self, text: &str, place: &str) -> Option<String> {
        privacy::finding(&self.private_words, text, place)
    }
}

/// Resolves an ordinary shot's output before the profile moves the working directory.
fn ordinary_output(workspace: &std::path::Path, look: bool) -> (PathBuf, Option<String>) {
    let wanted = std::env::var_os(ENV_OUT)
        .filter(|value| !value.is_empty())
        .map_or_else(
            || {
                if look {
                    workspace.join("work").join("screens").join("desktop")
                } else {
                    workspace.join("assets")
                }
            },
            PathBuf::from,
        );
    let wanted = std::path::absolute(&wanted).unwrap_or(wanted);
    let out_error = pleochroma_cut_test_support::screens_gate::output_folder_error(&wanted);
    (fs::canonicalize(&wanted).unwrap_or(wanted), out_error)
}

fn configured_remote(private_words: &mut Vec<String>) -> (Option<RemoteSeed>, Option<String>) {
    match remote_from_env(ENV_REMOTE) {
            Ok(None) => (None, None),
            Ok(Some(remote)) => {
                remote.extend_private_words(private_words);
                let note = format!(
                    "live renders use the remote of {ENV_REMOTE}; {} stay on this computer",
                    LOCAL_ONLY_SHOTS.join(", ")
                );
                (Some(remote), Some(note))
            }
            Err(reason) => (
                None,
                Some(format!(
                    "{ENV_REMOTE} is not used: {reason}; live renders stay local"
                )),
            ),
    }
}

