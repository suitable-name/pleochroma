//! The new-version check of the Pleochroma apps.
//!
//! Releases are published on GitHub with `v<version>` tags (`v0.7.3`). [`check`] asks the
//! GitHub API for the latest release (drafts and pre-releases excluded by the endpoint itself),
//! parses its tag and reports it when it is newer than the running app. Nothing is downloaded or
//! installed; the apps only point the user at the release page.
//!
//! The apps own the consent and the bookkeeping: [`UpdatePreferences`] is the serde record they
//! store in their settings (asked or not, enabled, last check, skipped version), and
//! [`UpdatePreferences::is_due`] / [`UpdatePreferences::should_notify`] are the rules. Every rule
//! is a pure function; only [`fetch_latest`] touches the network.
//!
//! Command-line tools use [`start_cli_check`]: a small state file ([`CliCheckState`]) holds the
//! time of the last check and the last seen tag, the notice is printed from that cache, and the
//! request (at most once a day) runs on its own thread so the tool never waits on the network.
//!
//! The check talks HTTPS only and trusts the bundled webpki root certificates. A network with TLS
//! inspection (a company proxy with its own root certificate) therefore makes every check fail
//! with [`CheckError::Network`].

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use semver::{BuildMetadata, Version};
use serde::{Deserialize, Serialize};

/// The GitHub repository the releases are published in (`owner/name`).
pub const REPOSITORY: &str = "suitable-name/pleochroma";
/// The GitHub API endpoint of the latest published release.
pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/suitable-name/pleochroma/releases/latest";
/// The prefix every accepted release-page link starts with (the link is opened in a browser).
pub const RELEASE_PAGE_PREFIX: &str = "https://github.com/suitable-name/pleochroma/releases/";
/// Seconds between two automatic checks.
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
/// Timeout of an automatic check in a GUI (the check runs on a background thread).
pub const GUI_TIMEOUT: Duration = Duration::from_secs(5);
/// Timeout of the check a command-line tool makes before its first line (it waits for it).
pub const CLI_TIMEOUT: Duration = Duration::from_secs(2);
/// The largest response body read (2 MiB). The release JSON grows with the notes and the assets
/// (about 1 to 2 KiB per asset); a larger answer fails as
/// `BadResponse("the answer is too large")`.
const MAX_BODY_BYTES: u64 = 2 * 1024 * 1024;

/// A published release newer than the running app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The version the tag names (`0.7.3` for `v0.7.3`).
    pub version: Version,
    /// The tag as published, trimmed (`v0.7.3`).
    pub tag: String,
    /// The release page, always under [`RELEASE_PAGE_PREFIX`]; built from the tag, never taken
    /// from the response.
    pub url: String,
}

/// Why a check gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CheckError {
    /// No connection, a timeout, a TLS or proxy failure.
    Network(String),
    /// GitHub's limit for anonymous requests (60 an hour per address) is used up.
    RateLimited,
    /// No published release, or the repository is not public.
    NoRelease,
    /// The answer was not a release with a `v<version>` tag (or was refused, too large or not
    /// UTF-8 text).
    BadResponse(String),
    /// The running app's own version is not a semantic version (a build-configuration error).
    OwnVersion(String),
}

impl std::fmt::Display for CheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Network(reason) => write!(f, "GitHub could not be reached: {reason}"),
            Self::RateLimited => write!(f, "GitHub's request limit is used up; try again later"),
            Self::NoRelease => write!(f, "no published release was found on GitHub"),
            Self::BadResponse(reason) => write!(f, "GitHub's answer was not understood: {reason}"),
            Self::OwnVersion(version) => {
                write!(
                    f,
                    "this app's version '{version}' is not a semantic version"
                )
            }
        }
    }
}

impl std::error::Error for CheckError {}

/// The update-check record an app keeps in its settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatePreferences {
    /// `None` until the user answered the "check for new versions?" question; then the answer.
    pub enabled: Option<bool>,
    /// Unix seconds of the last completed check (successful or not); 0 = never.
    pub last_check_unix: u64,
    /// A version the user chose to skip (`0.7.3`); it is not announced again.
    pub skipped_version: Option<String>,
}

impl UpdatePreferences {
    /// Whether the app still has to ask the user.
    #[must_use]
    pub const fn needs_consent(&self) -> bool {
        self.enabled.is_none()
    }

    /// Whether an automatic check is due at `now_unix`: enabled and at least
    /// [`CHECK_INTERVAL_SECS`] since the last one (a clock set back counts as due).
    #[must_use]
    pub const fn is_due(&self, now_unix: u64) -> bool {
        matches!(self.enabled, Some(true)) && interval_elapsed(self.last_check_unix, now_unix)
    }

    /// Whether `release` should be announced (it is not the skipped version; build metadata is
    /// ignored).
    #[must_use]
    pub fn should_notify(&self, release: &Release) -> bool {
        self.skipped_version
            .as_deref()
            .and_then(parse_version)
            .is_none_or(|skipped| without_build(&skipped) != without_build(&release.version))
    }
}

/// Whether [`CHECK_INTERVAL_SECS`] have passed since `last_check_unix` (a clock set back counts
/// as passed).
const fn interval_elapsed(last_check_unix: u64, now_unix: u64) -> bool {
    now_unix < last_check_unix || now_unix - last_check_unix >= CHECK_INTERVAL_SECS
}

/// `version` without its build metadata (`0.7.3+b1` -> `0.7.3`); versions are compared without it.
fn without_build(version: &Version) -> Version {
    let mut plain = version.clone();
    plain.build = BuildMetadata::EMPTY;
    plain
}

/// The release a tag names: `None` unless the trimmed tag is `v<version>`. The page link is built
/// here from the tag (a semantic version, so its characters are safe in a link and a terminal).
fn release_from_tag(tag: &str) -> Option<Release> {
    let tag = tag.trim();
    let version = parse_version(tag)?;
    Some(Release {
        version,
        tag: tag.to_owned(),
        url: format!("{RELEASE_PAGE_PREFIX}tag/{tag}"),
    })
}

/// The version a release tag names: `v0.7.3` / `V0.7.3` / `0.7.3` -> `0.7.3`; `None` for anything
/// that is not a semantic version.
#[must_use]
pub fn parse_version(tag: &str) -> Option<Version> {
    let trimmed = tag.trim();
    let bare = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    Version::parse(bare).ok()
}

/// `latest` when it is newer than `current` and not a pre-release; a running pre-release is
/// offered the final release of the same version. Build metadata (`+b1`) is ignored.
#[must_use]
pub fn newer(current: &Version, latest: Release) -> Option<Release> {
    (latest.version.pre.is_empty() && without_build(&latest.version) > without_build(current))
        .then_some(latest)
}

/// The fields of GitHub's release JSON the check reads (the page link in the answer is not used).
#[derive(Deserialize)]
struct ReleaseJson {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Parses GitHub's latest-release JSON into a [`Release`].
///
/// # Errors
///
/// [`CheckError::BadResponse`] for invalid JSON, a draft or pre-release, a tag that is not
/// `v<version>`. The page link is built from the tag under [`RELEASE_PAGE_PREFIX`].
pub fn parse_release(json: &str) -> Result<Release, CheckError> {
    let release: ReleaseJson =
        serde_json::from_str(json).map_err(|e| CheckError::BadResponse(e.to_string()))?;
    if release.draft || release.prerelease {
        return Err(CheckError::BadResponse(
            "the latest release is a draft or a pre-release".to_owned(),
        ));
    }
    release_from_tag(&release.tag_name).ok_or_else(|| {
        CheckError::BadResponse(format!(
            "tag '{}' is not v<version>",
            release.tag_name.escape_debug()
        ))
    })
}

/// The error for a non-success HTTP status. GitHub answers 403 both for the rate limit and for
/// other refusals (a blocked agent, abuse rules); only a 429, a 403 with no requests remaining
/// (`remaining` is the `x-ratelimit-remaining` header) or a 403 with a `retry-after` header is the
/// limit.
fn classify_status(status: u16, remaining: Option<&str>, has_retry_after: bool) -> CheckError {
    match status {
        404 => CheckError::NoRelease,
        429 => CheckError::RateLimited,
        403 if has_retry_after || remaining.is_some_and(|value| value.trim() == "0") => {
            CheckError::RateLimited
        }
        other => CheckError::BadResponse(format!("HTTP status {other}")),
    }
}

/// Asks GitHub for the latest published release. `app` names the asking app and its version for
/// the `User-Agent` header GitHub requires (`pleochroma-cut/0.7.2`).
///
/// # Errors
///
/// See [`CheckError`].
pub fn fetch_latest(app: &str, timeout: Duration) -> Result<Release, CheckError> {
    fetch_from(LATEST_RELEASE_URL, app, timeout, true)
}

/// [`fetch_latest`] against `url`. `https_only` is `true` for the real endpoint; the tests ask a
/// local server over plain HTTP.
fn fetch_from(
    url: &str,
    app: &str,
    timeout: Duration,
    https_only: bool,
) -> Result<Release, CheckError> {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(app)
        .https_only(https_only)
        .http_status_as_error(false)
        .build();
    let agent = ureq::Agent::from(config);
    let mut response = agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(|error| CheckError::Network(error.to_string()))?;
    if !response.status().is_success() {
        let headers = response.headers();
        return Err(classify_status(
            response.status().as_u16(),
            headers
                .get("x-ratelimit-remaining")
                .and_then(|value| value.to_str().ok()),
            headers.contains_key("retry-after"),
        ));
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY_BYTES)
        .read_to_string()
        .map_err(|error| match error {
            ureq::Error::BodyExceedsLimit(_) => {
                CheckError::BadResponse("the answer is too large".to_owned())
            }
            ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::InvalidData => {
                CheckError::BadResponse("the answer is not UTF-8 text".to_owned())
            }
            other => CheckError::Network(other.to_string()),
        })?;
    parse_release(&body)
}

/// The whole check: the latest release when it is newer than `current_version` (the app's
/// `CARGO_PKG_VERSION`), `Ok(None)` when the app is up to date.
///
/// # Errors
///
/// See [`CheckError`]; also [`CheckError::OwnVersion`] when `current_version` itself does not
/// parse (a build-configuration error, reported rather than hidden).
pub fn check(
    app_name: &str,
    current_version: &str,
    timeout: Duration,
) -> Result<Option<Release>, CheckError> {
    let current = parse_version(current_version)
        .ok_or_else(|| CheckError::OwnVersion(current_version.to_owned()))?;
    let latest = fetch_latest(&format!("{app_name}/{current_version}"), timeout)?;
    Ok(newer(&current, latest))
}

/// The flag that skips a command-line tool's check (accepted anywhere, removed before parsing).
pub const NO_UPDATE_CHECK_FLAG: &str = "--no-update-check";
/// The environment variable that skips a command-line tool's check when set to anything.
pub const NO_UPDATE_CHECK_ENV: &str = "PLEOCHROMA_NO_UPDATE_CHECK";

/// For a command-line tool: removes every [`NO_UPDATE_CHECK_FLAG`] from `args`.
///
/// Returns whether the check should run: the flag was not given and `env_value` (the value of
/// [`NO_UPDATE_CHECK_ENV`], from `std::env::var_os`) is unset.
pub fn take_update_check(args: &mut Vec<String>, env_value: Option<&std::ffi::OsStr>) -> bool {
    let before = args.len();
    args.retain(|arg| arg != NO_UPDATE_CHECK_FLAG);
    args.len() == before && env_value.is_none()
}

/// For a command-line tool: the notice line when a newer release exists.
///
/// Asks with [`CLI_TIMEOUT`] and waits for the answer, with no daily rule; `None` when up to
/// date or when GitHub cannot be asked (the tool then prints nothing). Call it from a thread of
/// its own, or use [`start_cli_check`]. `app_name` is the tool's name, `current_version` its
/// `CARGO_PKG_VERSION`.
#[must_use]
pub fn cli_notice(app_name: &str, current_version: &str) -> Option<String> {
    check(app_name, current_version, CLI_TIMEOUT)
        .ok()
        .flatten()
        .map(|release| notice_line(&release, current_version))
}

/// What a command-line tool remembers between runs: when it last asked GitHub and which tag it
/// saw, so the notice is printed from this record and the request is made once a day.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CliCheckState {
    /// Unix seconds of the last request (successful or not); 0 = never.
    pub last_check_unix: u64,
    /// The tag of the latest release the last successful request saw (`v0.7.3`).
    pub last_seen_tag: Option<String>,
}

impl CliCheckState {
    /// Whether a request is due at `now_unix`: at least [`CHECK_INTERVAL_SECS`] since the last
    /// one (a clock set back counts as due).
    #[must_use]
    pub const fn is_due(&self, now_unix: u64) -> bool {
        interval_elapsed(self.last_check_unix, now_unix)
    }

    /// The remembered release when it is newer than `current`; no request is made.
    #[must_use]
    pub fn cached_release(&self, current: &Version) -> Option<Release> {
        let release = release_from_tag(self.last_seen_tag.as_deref()?)?;
        newer(current, release)
    }

    /// Reads the record at `path`; a missing or unreadable file gives the empty record (check
    /// due, nothing seen).
    #[must_use]
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the record to `path` (through a uniquely named temporary file next to it); failures
    /// are ignored,
    /// the check then simply runs again next time.
    pub fn save(&self, path: &Path) {
        let Ok(text) = serde_json::to_string(self) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // A name of its own per process and per call, so two tools saving at once never share a
        // temporary file. Same folder, so the rename stays atomic.
        let temporary = path.with_extension(format!(
            "{}.{}.tmp",
            std::process::id(),
            SAVE_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        if std::fs::write(&temporary, text).is_ok() && std::fs::rename(&temporary, path).is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
    }
}

/// The default place of a command-line tool's [`CliCheckState`].
///
/// That is `%LOCALAPPDATA%` on Windows,
/// `$XDG_STATE_HOME` or `~/.local/state` elsewhere, then `pleochroma/update-check.json`. `None`
/// when the base folder cannot be found (an unset or empty variable counts as not found).
#[must_use]
pub fn default_state_path() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())?)
    } else if let Some(state) = std::env::var_os("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(state)
    } else {
        PathBuf::from(std::env::var_os("HOME").filter(|v| !v.is_empty())?).join(".local/state")
    };
    Some(base.join("pleochroma").join("update-check.json"))
}

/// Counts the saves of this process, for the name of the temporary file of
/// [`CliCheckState::save`].
static SAVE_COUNTER: AtomicU32 = AtomicU32::new(0);

/// The seconds since the Unix epoch (0 for a clock before it).
fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// A command-line tool's update check in flight; see [`start_cli_check`].
#[derive(Debug)]
pub struct CliCheck {
    /// The notice from the remembered record.
    cached: Option<String>,
    /// The answer of the request thread, when one was started.
    receiver: Option<mpsc::Receiver<Option<String>>>,
}

impl CliCheck {
    /// The notice line to print at exit: the answer of this run's request if it has already
    /// arrived, else the notice from the remembered record. Never waits.
    #[must_use]
    pub fn finish(self) -> Option<String> {
        match self.receiver.and_then(|receiver| receiver.try_recv().ok()) {
            Some(fresh) => fresh,
            None => self.cached,
        }
    }
}

/// For a command-line tool: starts the daily check without waiting on the network.
///
/// The record at `state_path` (see [`default_state_path`]) gives the cached notice at once. When a
/// request is due (once every [`CHECK_INTERVAL_SECS`]) it runs on a thread of its own with
/// [`CLI_TIMEOUT`], updates the record and is not joined; the tool calls [`CliCheck::finish`] when
/// it is done and prints the line, if any. With `state_path` `None` nothing is remembered and
/// nothing is requested. When `current_version` is not a semantic version nothing is requested
/// and no notice is given ([`check`] reports it as [`CheckError::OwnVersion`]).
#[must_use]
pub fn start_cli_check(
    app_name: &str,
    current_version: &str,
    state_path: Option<&Path>,
) -> CliCheck {
    let none = CliCheck {
        cached: None,
        receiver: None,
    };
    let (Some(path), Some(current)) = (state_path, parse_version(current_version)) else {
        return none;
    };
    let state = CliCheckState::load(path);
    let cached = state
        .cached_release(&current)
        .map(|release| notice_line(&release, current_version));
    if !state.is_due(now_unix()) {
        return CliCheck {
            cached,
            receiver: None,
        };
    }
    let (sender, receiver) = mpsc::channel();
    let agent = format!("{app_name}/{current_version}");
    let current_text = current_version.to_owned();
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let fetched = fetch_latest(&agent, CLI_TIMEOUT);
        let mut record = CliCheckState::load(&path);
        record.last_check_unix = now_unix();
        // A failed request keeps the remembered tag, still counts as a check and sends nothing, so
        // the tool falls back to the cached notice.
        let line = fetched.ok().map(|release| {
            record.last_seen_tag = Some(release.tag.clone());
            newer(&current, release).map(|release| notice_line(&release, &current_text))
        });
        record.save(&path);
        if let Some(line) = line {
            // The tool may have exited already; nobody is left to read the answer then.
            let _ = sender.send(line);
        }
    });
    CliCheck {
        cached,
        receiver: Some(receiver),
    }
}

/// The one-line notice of a newer release, the same in every app:
/// `Pleochroma 0.7.3 is available (this is 0.7.2): <url>`.
#[must_use]
pub fn notice_line(release: &Release, current_version: &str) -> String {
    format!(
        "Pleochroma {} is available (this is {current_version}): {}",
        release.version, release.url
    )
}

#[cfg(test)]
mod tests;
