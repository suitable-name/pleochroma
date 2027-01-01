//! API-01: the legacy parallel search entry points remain as deprecated compatibility bridges
//! (since 0.13.0) that callers must not resurrect.

const OPTIMIZER_ENV: &str = include_str!("../src/env/optimizer_env.rs");
const RETARGET_ENV: &str = include_str!("../src/env/retarget_env.rs");
const CONTINUATIONS: &str = include_str!("../src/env/continuations.rs");

const DEPRECATED_PREFIX: &str = "#[deprecated(since = \"0.13.0\"";

/// The attributes directly attached to the single `pub fn <function>(` in `source`, with no
/// intervening item.
fn attributes_above<'a>(source: &'a str, function: &str) -> Vec<&'a str> {
    let marker = format!("pub fn {function}(");
    assert_eq!(
        source.matches(&marker).count(),
        1,
        "expected one `{marker}`"
    );
    let start = source.find(&marker).expect("counted above");
    source[..start]
        .lines()
        .rev()
        .take_while(|line| line.trim_start().starts_with("#["))
        .map(str::trim)
        .collect()
}

fn assert_deprecated_bridge(source: &str, function: &str) {
    let attributes = attributes_above(source, function);
    assert!(
        attributes
            .iter()
            .any(|attribute| attribute.starts_with(DEPRECATED_PREFIX)),
        "`{function}` must carry `{DEPRECATED_PREFIX}...` directly above its `pub fn`"
    );
}

/// API-01: `OptimizerEnv`'s four compatibility bridges carry `#[deprecated(since = "0.13.0"` above
/// their `pub fn`.
#[test]
fn optimizer_env_compatibility_bridges_are_deprecated_since_0_13_0() {
    for function in [
        "oracle_outcome_with",
        "step_scaled_with",
        "oracle_outcome_adaptive",
        "step_scaled_adaptive",
    ] {
        assert_deprecated_bridge(OPTIMIZER_ENV, function);
    }
}

/// API-01: `RetargetEnv`'s four compatibility bridges carry `#[deprecated(since = "0.13.0"` above
/// their `pub fn`.
#[test]
fn retarget_env_compatibility_bridges_are_deprecated_since_0_13_0() {
    for function in [
        "oracle_outcome_with",
        "step_scaled_with",
        "oracle_outcome_adaptive",
        "step_scaled_adaptive",
    ] {
        assert_deprecated_bridge(RETARGET_ENV, function);
    }
}

/// API-01: both staged compatibility bridges emitted by the `continuations!` macro carry
/// `#[deprecated(since = "0.13.0"` above their `pub fn`.
#[test]
fn staged_compatibility_bridges_are_deprecated_since_0_13_0() {
    for function in ["prepare_step_scaled_adaptive", "advance_step_adaptive"] {
        assert_deprecated_bridge(CONTINUATIONS, function);
    }
}
