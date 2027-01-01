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
//! time of the last check, the start of the last request and the last seen tag, the notice is
//! printed from that cache, and the request (at most once a day) runs on its own thread so the
//! tool never waits on the network. The start of a request is recorded before the request runs:
//! a request that did not come back (the tool ended first) is tried again after an hour, one
//! that came back is repeated after a day.
//!
//! Several tools share the state file. Deciding that a request is due and recording its start are
//! one step under a lock on the `update-check.lock` file next to it, so tools that start together
//! make one request; no tool waits for another one's request. Each start gets a number, and an
//! answer is recorded only while its number is still the latest, so a request that comes back
//! after a retry took over changes nothing. A folder that cannot be locked or written gets no
//! request.
//!
//! The check talks HTTPS only, and a redirect is followed only to another HTTPS address. It
//! trusts the bundled webpki root certificates. A network with TLS inspection (a company proxy
//! with its own root certificate) therefore makes every check fail with [`CheckError::Network`].

mod state;

use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use semver::{BuildMetadata, Version};
use serde::{Deserialize, Serialize};
use ureq::ResponseExt;

pub use state::CliCheckState;
use state::{Completion, claim_attempt, remove_stale_temporaries};

/// The GitHub repository the releases are published in (`owner/name`).
pub const REPOSITORY: &str = "suitable-name/pleochroma";
/// The GitHub API endpoint of the latest published release.
pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/suitable-name/pleochroma/releases/latest";
/// The prefix every accepted release-page link starts with (the link is opened in a browser).
pub const RELEASE_PAGE_PREFIX: &str = "https://github.com/suitable-name/pleochroma/releases/";
/// Seconds between two automatic checks.
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
/// Seconds before a request that did not come back (the tool ended first) is tried again.
pub const ATTEMPT_RETRY_SECS: u64 = 60 * 60;
/// Timeout of an automatic check in a GUI (the check runs on a background thread).
pub const GUI_TIMEOUT: Duration = Duration::from_secs(5);
/// Timeout of the request a command-line tool makes.
///
/// The tool does not wait for it: [`start_cli_check`] runs the request on a thread of its own,
/// [`CliCheck::finish`] never waits and [`CliCheck::report_when_known`] reports from a thread of
/// its own.
pub const CLI_TIMEOUT: Duration = Duration::from_secs(2);
/// The largest response body read (2 MiB). The release JSON grows with the notes and the assets
/// (about 1 to 2 KiB per asset); a larger answer fails as
/// `BadResponse("the answer is too large")`.
pub const MAX_BODY_BYTES: u64 = 2 * 1024 * 1024;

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
/// here from the tag (a semantic version: ASCII letters, digits, '.', '-' and '+' only, so the
/// tag is safe in a link and a terminal).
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
/// The agent speaks HTTPS only, and an answer that was reached through a redirect to an address
/// that is not HTTPS is refused.
///
/// # Errors
///
/// See [`CheckError`].
pub fn fetch_latest(app: &str, timeout: Duration) -> Result<Release, CheckError> {
    fetch_with(&production_agent(app, timeout), LATEST_RELEASE_URL)
}

/// The settings every agent of this crate shares: the timeout, the `User-Agent`, status codes
/// as answers (not errors) and the redirect history that [`refuse_downgrade`] reads.
fn agent_settings(
    app: &str,
    timeout: Duration,
) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .user_agent(app)
        .http_status_as_error(false)
        .save_redirect_history(true)
}

/// The agent [`fetch_latest`] uses: it refuses a plain-HTTP address before it connects.
fn production_agent(app: &str, timeout: Duration) -> ureq::Agent {
    ureq::Agent::from(agent_settings(app, timeout).https_only(true).build())
}

/// Whether every address of a redirect chain after the first (the redirect targets) is HTTPS.
fn all_targets_are_https(history: &[ureq::http::Uri]) -> bool {
    history
        .iter()
        .skip(1)
        .all(|uri| uri.scheme_str() == Some("https"))
}

/// Refuses an answer that was reached through a redirect to an address that is not HTTPS.
fn refuse_downgrade(response: &ureq::http::Response<ureq::Body>) -> Result<(), CheckError> {
    let history = response.get_redirect_history().unwrap_or_default();
    if all_targets_are_https(history) {
        Ok(())
    } else {
        Err(CheckError::BadResponse(
            "redirected to an address that is not HTTPS".to_owned(),
        ))
    }
}

/// The latest release as `agent` gets it from `url`.
fn fetch_with(agent: &ureq::Agent, url: &str) -> Result<Release, CheckError> {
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
    refuse_downgrade(&response)?;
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

/// The seconds since the Unix epoch (0 for a clock before it): the clock of the daily check.
#[must_use]
pub fn now_unix() -> u64 {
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
    /// The notice from the remembered record, as it stands at the start: no request is made and
    /// nothing waits. A long-running command (`serve`, `join`) logs it at start, because it never
    /// reaches [`CliCheck::finish`] in a way a service journal would show.
    #[must_use]
    pub fn remembered_notice(&self) -> Option<&str> {
        self.cached.as_deref()
    }

    /// The notice line to print at exit: the answer of this run's request if it has already
    /// arrived, else the notice from the remembered record. Never waits.
    #[must_use]
    pub fn finish(self) -> Option<String> {
        match self.receiver.and_then(|receiver| receiver.try_recv().ok()) {
            Some(fresh) => fresh,
            None => self.cached,
        }
    }

    /// For a program that keeps running (a window): hands the notice to `report` once and never
    /// blocks the caller. Without a request in flight the remembered notice is reported at once,
    /// on the calling thread. With one, a thread named "update-notice" waits for the request
    /// thread: the fresh answer is reported if it names a newer release, nothing if it says up
    /// to date, and the remembered notice if the request failed. When a later request of another
    /// tool replaced this one, the notice of the record as it then stands is the answer. When the
    /// waiting thread cannot start, nothing is reported.
    pub fn report_when_known<F>(self, report: F)
    where
        F: FnOnce(String) + Send + 'static,
    {
        let Self { cached, receiver } = self;
        let Some(receiver) = receiver else {
            if let Some(line) = cached {
                report(line);
            }
            return;
        };
        let _ = std::thread::Builder::new()
            .name("update-notice".to_owned())
            .spawn(move || {
                let line = receiver.recv().unwrap_or(cached);
                if let Some(line) = line {
                    report(line);
                }
            });
    }
}

/// For a command-line tool: starts the daily check without waiting on the network.
///
/// The record at `state_path` (see [`default_state_path`]) gives the cached notice at once. When a
/// request is due (once every [`CHECK_INTERVAL_SECS`]) it runs on a thread of its own with
/// [`CLI_TIMEOUT`], updates the record and is not joined; the tool calls [`CliCheck::finish`] when
/// it is done and prints the line, if any. The start of the request is recorded before it runs:
/// a request that did not come back (the tool ended first) is tried again after
/// [`ATTEMPT_RETRY_SECS`], one that came back is repeated after [`CHECK_INTERVAL_SECS`]. Of
/// the tools that share the record only one makes a due request, and an answer that arrives
/// after a later request started is not recorded. With
/// `state_path` `None` nothing is remembered and nothing is requested. When `current_version` is
/// not a semantic version nothing is requested and no notice is given ([`check`] reports it as
/// [`CheckError::OwnVersion`]).
#[must_use]
pub fn start_cli_check(
    app_name: &str,
    current_version: &str,
    state_path: Option<&Path>,
) -> CliCheck {
    start_cli_check_clocked(app_name, current_version, state_path, now_unix, |agent| {
        fetch_latest(agent, CLI_TIMEOUT)
    })
}

/// [`start_cli_check`] with a fixed time (`now`, Unix seconds) and the request (`fetch`, given
/// the `User-Agent` text) as parameters.
#[must_use]
pub fn start_cli_check_with<F>(
    app_name: &str,
    current_version: &str,
    state_path: Option<&Path>,
    now: u64,
    fetch: F,
) -> CliCheck
where
    F: FnOnce(&str) -> Result<Release, CheckError> + Send + 'static,
{
    start_cli_check_clocked(app_name, current_version, state_path, move || now, fetch)
}

/// [`start_cli_check`] with a live clock (Unix seconds) and the request as parameters.
///
/// The clock is read again while the request is claimed (see [`claim_attempt`]), so a program
/// that stalls after its start claims with the time it has then.
#[must_use]
pub fn start_cli_check_clocked<C, F>(
    app_name: &str,
    current_version: &str,
    state_path: Option<&Path>,
    clock: C,
    fetch: F,
) -> CliCheck
where
    C: Fn() -> u64,
    F: FnOnce(&str) -> Result<Release, CheckError> + Send + 'static,
{
    start_claiming(app_name, current_version, state_path, clock, || {}, fetch)
}

/// [`start_cli_check_clocked`] with a step that runs while a due request is being claimed (see
/// [`claim_attempt`]).
fn start_claiming<F>(
    app_name: &str,
    current_version: &str,
    state_path: Option<&Path>,
    clock: impl Fn() -> u64,
    before_claim: impl FnOnce(),
    fetch: F,
) -> CliCheck
where
    F: FnOnce(&str) -> Result<Release, CheckError> + Send + 'static,
{
    let none = CliCheck {
        cached: None,
        receiver: None,
    };
    let (Some(path), Some(current)) = (state_path, parse_version(current_version)) else {
        return none;
    };
    let (state, claim) = claim_attempt(path, clock, before_claim);
    let cached = state
        .cached_release(&current)
        .map(|release| notice_line(&release, current_version));
    let Some(claim) = claim else {
        return CliCheck {
            cached,
            receiver: None,
        };
    };
    remove_stale_temporaries(path, SystemTime::now());
    let (sender, receiver) = mpsc::channel();
    let agent = format!("{app_name}/{current_version}");
    let current_text = current_version.to_owned();
    let path = path.to_path_buf();
    let started = std::thread::Builder::new()
        .name("update-check".to_owned())
        .spawn(move || {
            let fetched = fetch(&agent);
            let seen_tag = fetched.as_ref().ok().map(|release| release.tag.as_str());
            let notice = |release: Release| notice_line(&release, &current_text);
            let line = match claim.complete(&path, seen_tag) {
                // A failed request keeps the remembered tag, still counts as a check and sends
                // nothing, so the tool falls back to the cached notice.
                Completion::Counted => fetched
                    .ok()
                    .map(|release| newer(&current, release).map(notice)),
                // This answer is obsolete: what the record says now is the answer.
                Completion::Replaced(record) => Some(record.cached_release(&current).map(notice)),
                Completion::Unverified => None,
            };
            if let Some(line) = line {
                // The tool may have exited already; nobody is left to read the answer then.
                let _ = sender.send(line);
            }
        });
    // A thread that cannot start means no fresh answer: the tool shows the cached notice.
    CliCheck {
        cached,
        receiver: started.is_ok().then_some(receiver),
    }
}

/// The sentence about a newer release, the same in every app.
///
/// `Pleochroma 0.7.3 is available (this is 0.7.2)`, without a full stop, so that a caller can
/// go on.
#[must_use]
pub fn notice_sentence(release: &Release, current_version: &str) -> String {
    format!(
        "Pleochroma {} is available (this is {current_version})",
        release.version
    )
}

/// The one-line notice of a newer release, the same in every app:
/// `Pleochroma 0.7.3 is available (this is 0.7.2): <url>`.
#[must_use]
pub fn notice_line(release: &Release, current_version: &str) -> String {
    format!(
        "{}: {}",
        notice_sentence(release, current_version),
        release.url
    )
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_claim;
#[cfg(test)]
mod tests_requests;
