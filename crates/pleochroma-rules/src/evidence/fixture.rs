//! A known-good ledger over an in-memory package. Every defect test changes one thing of it.

use std::path::PathBuf;

use super::{
    inventory,
    records::{self, Ledger},
    source::Sources,
};

pub const A: &str = "00000000000000a1";
pub const B: &str = "00000000000000b2";
pub const SPLIT: &str = "00000000000000a1/both-engines-trace (WK-335)";
pub const CONTROL: &str = "00000000000000b2/cpu-only-has-no-gpu-samples (WK-336)";
pub const MANIFEST_FILE: &str = "apps/fixture-worker/Cargo.toml";
pub const ROOT_FILE: &str = "apps/fixture-worker/src/lib.rs";
pub const CODE_FILE: &str = "apps/fixture-worker/src/hybrid.rs";
pub const SPLIT_TEST: &str = "hybrid::tests::both_engines_trace";
pub const CONTROL_TEST: &str = "hybrid::tests::cpu_only_control";

const PACKAGE: &str = r#"[package]
name = "fixture-worker"

[features]
default = ["gui"]
gui = ["worker"]
worker = []
gpu = ["worker"]
"#;

const ROOT: &str = "#[cfg(feature = \"worker\")]\nmod hybrid;\n";

pub const CODE: &str = r"pub fn serve() {}

#[cfg(test)]
mod tests {
    #[test]
    fn both_engines_trace() {
        let served = serve();
        assert!(served.gpu > 0);
        assert!(served.cpu > 0);
    }

    #[test]
    fn cpu_only_control() {
        assert_eq!(serve().gpu, 0);
    }
}
";

pub const HIERARCHY: &str = "T8.2-P3\t00000000000000a1 00000000000000b2";

pub const INVENTORY: [&str; 2] = [
    "00000000000000a1\tT8.2-P3\tWK-335\tboth-engines-trace\trequired\tBoth engines trace",
    "00000000000000b2\tT8.2-P3\tWK-336\tcpu-only-has-no-gpu-samples\trequired\tThe CPU alone",
];

pub const DEMANDS: &str = "00000000000000a1\tboth-engines-trace\tengines\tserved.gpu ;; served.cpu";

/// The two good records.
pub fn records() -> [String; 2] {
    let split = [
        A,
        "both-engines-trace",
        "fixture-worker",
        "lib",
        "default",
        SPLIT_TEST,
        "apps/fixture-worker/src/hybrid.rs::serve",
        "assert!(served.gpu > 0) ;; assert!(served.cpu > 0)",
        "a hybrid request",
        "samples of both engines",
        "test:hybrid::tests::cpu_only_control",
        "the request is traced by one engine",
        "reviewed",
    ];
    let control = [
        B,
        "cpu-only-has-no-gpu-samples",
        "fixture-worker",
        "lib",
        "default",
        CONTROL_TEST,
        "apps/fixture-worker/src/hybrid.rs::serve",
        "assert_eq!(serve().gpu, 0)",
        "a CPU-only request",
        "no GPU sample",
        "same:the count is read from the served request",
        "a CPU-only request reaches the GPU",
        "reviewed",
    ];
    [split.join("\t"), control.join("\t")]
}

/// A reader that holds only the fixture package.
pub fn sources() -> Sources {
    let mut sources = Sources::new(PathBuf::from("no-such-workspace"));
    sources.replace(MANIFEST_FILE, PACKAGE);
    sources.replace(ROOT_FILE, ROOT);
    sources.replace(CODE_FILE, CODE);
    sources
}

/// The audit of the fixture manifest with the given inventory, records and sources.
pub fn audit(inventory: &[&str], rows: &[String], sources: &mut Sources) -> Result<Ledger, String> {
    let joined = |problems: Vec<String>| problems.join("\n");
    let leaves = inventory::hierarchy(HIERARCHY).map_err(joined)?;
    let manifest = inventory::manifest(&leaves, &inventory.join("\n"), "WK-").map_err(joined)?;
    let demands = records::demands(&manifest, DEMANDS).map_err(joined)?;
    records::audit(&manifest, &demands, &rows.join("\n"), sources).map_err(joined)
}

/// `text` with its one occurrence of `from` replaced.
pub fn changed(text: &str, from: &str, to: &str) -> String {
    assert_eq!(text.matches(from).count(), 1, "mutation site {from}");
    text.replace(from, to)
}
