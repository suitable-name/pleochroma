//! The keepalive figure of `src/serve/socket.rs`: the doc names how long a vanished peer takes to
//! be detected, and that figure is computed here from the two constants and the operating
//! system's probe count (9 on Linux, 10 on Windows), so a change of a constant that leaves the
//! sentence behind fails.

use super::tree::worker_dir;

/// The probe count of the operating systems' default, which the doc names.
const PROBES_LINUX: u64 = 9;
const PROBES_WINDOWS: u64 = 10;

/// Sentences that were wrong and must not come back, per source file below `src/serve/`.
const GONE_SENTENCES: &[(&str, &str)] = &[
    ("socket.rs", "fail fast"),
    ("socket.rs", "about twice"),
    ("tls.rs", "residual cost is bounded"),
    ("lifecycle.rs", "about twice"),
];

/// The seconds of `const NAME: Duration = Duration::from_secs(N);` in `source`.
fn constant_seconds(source: &str, name: &str) -> Option<u64> {
    let start = source.find(&format!("const {name}: Duration"))?;
    let rest = &source[start..];
    let call = rest.find("from_secs(")? + "from_secs(".len();
    let digits: String = rest[call..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// The words the doc must use for a detection time of `seconds`.
fn spoken(seconds: u64) -> Option<&'static str> {
    const WORDS: [&str; 5] = [
        "about a minute",
        "about two minutes",
        "about three minutes",
        "about four minutes",
        "about five minutes",
    ];
    let minutes = usize::try_from((seconds + 30) / 60).ok()?;
    minutes.checked_sub(1).and_then(|at| WORDS.get(at)).copied()
}

/// What is wrong with the keepalive docs of `socket_source`.
pub fn keepalive_problems(socket_source: &str) -> Vec<String> {
    let (Some(idle), Some(interval)) = (
        constant_seconds(socket_source, "TCP_KEEPALIVE_IDLE"),
        constant_seconds(socket_source, "TCP_KEEPALIVE_INTERVAL"),
    ) else {
        return vec!["socket.rs: the two keepalive constants are not found".to_owned()];
    };
    let compact = socket_source
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let compact = compact.replace("/// ", "");
    let mut problems = Vec::new();
    if !compact.contains(&format!(
        "({PROBES_LINUX} on Linux, {PROBES_WINDOWS} on Windows)"
    )) {
        problems.push(format!(
            "socket.rs: the doc does not name the probe counts ({PROBES_LINUX} on Linux, {PROBES_WINDOWS} on Windows)"
        ));
    }
    for (system, probes) in [("Linux", PROBES_LINUX), ("Windows", PROBES_WINDOWS)] {
        let detection = idle + probes * interval;
        match spoken(detection) {
            Some(words) if compact.contains(words) => {}
            Some(words) => problems.push(format!(
                "socket.rs: {system} detects a vanished peer after {detection} s but the doc does not say \"{words}\""
            )),
            None => problems.push(format!(
                "socket.rs: {system} detection time {detection} s has no wording in this test"
            )),
        }
    }
    problems
}

/// The sentences of `GONE_SENTENCES` that are back.
pub fn gone_sentence_problems() -> Vec<String> {
    GONE_SENTENCES
        .iter()
        .filter_map(|(file, sentence)| {
            let path = worker_dir().join("src").join("serve").join(file);
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
            // The test module of a file may name the sentence it forbids.
            let code = text.split("#[cfg(test)]").next().unwrap_or("");
            let compact = code
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .replace("/// ", "")
                .replace("// ", "");
            compact
                .contains(sentence)
                .then(|| format!("serve/{file}: the sentence \"{sentence}\" is back"))
        })
        .collect()
}

/// The text of `src/serve/socket.rs`.
pub fn socket_source() -> String {
    let path = worker_dir().join("src").join("serve").join("socket.rs");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn the_keepalive_figure_follows_the_constants() {
    let sample = |idle: u64, interval: u64, words: &str| {
        format!(
            "/// idle\nconst TCP_KEEPALIVE_IDLE: Duration = Duration::from_secs({idle});\n/// ({PROBES_LINUX} on\n/// Linux, {PROBES_WINDOWS} on Windows) so {words}.\nconst TCP_KEEPALIVE_INTERVAL: Duration = Duration::from_secs({interval});\n"
        )
    };
    assert_eq!(
        keepalive_problems(&sample(30, 10, "about two minutes")),
        [] as [String; 0]
    );
    // A longer interval leaves the old sentence behind.
    assert_ne!(
        keepalive_problems(&sample(30, 20, "about two minutes")),
        [] as [String; 0]
    );
    assert_eq!(
        keepalive_problems(&sample(30, 20, "about four minutes")),
        [] as [String; 0]
    );
    assert_ne!(keepalive_problems("no constants here"), [] as [String; 0]);
}
