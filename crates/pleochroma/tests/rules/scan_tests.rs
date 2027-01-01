//! What the scans of `main.rs` read and how its wording entries apply: the same scan
//! constructors, run on the crate and on small trees made for one breach each.

use std::path::{Path, PathBuf};

use pleochroma_rules::{
    AllowFile, Breach, ENCODING, FILE_LENGTH, Rules, WORDING, check_source, evaluate_with_files,
};

use super::{allow_wording, crate_dir, data_encoding_breaches, data_scan_of, source_scan_of};

/// A tree below the temporary folder, removed when dropped.
struct Tree(PathBuf);

impl Tree {
    fn new(name: &str) -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "pleochroma-rules-{name}-{}-{nonce}",
            std::process::id()
        ));
        for dir in ["src", "build", "data/provenance", "tests/data", "docs"] {
            std::fs::create_dir_all(root.join(dir)).expect("a fixture folder");
        }
        Self(root)
    }

    fn write(&self, path: &str, bytes: &[u8]) {
        std::fs::write(self.0.join(path), bytes).expect("a fixture file");
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn breach(path: &str, line: usize, rule: &'static str, text: &str) -> Breach {
    Breach {
        path: path.to_owned(),
        line,
        rule,
        text: text.to_owned(),
        words: Vec::new(),
    }
}

/// The root build script is part of the source scan. Fails when `build.rs`
/// leaves the standard files, although `build/` is still walked.
#[test]
fn the_source_scan_reads_the_root_build_script() {
    let files = source_scan_of(crate_dir())
        .walk()
        .expect("the crate sources can be read");
    assert!(
        files.iter().any(|file| file.path == "build.rs"),
        "the source scan misses build.rs"
    );

    let tree = Tree::new("build-script");
    tree.write("src/lib.rs", b"//! A fixture.\n");
    tree.write("build/lib.rs", b"mod source_files;\n");
    tree.write("build/source_files.rs", b"//! A build module.\n");
    let script = |lines: usize| format!("fn main() {{}}\n{}", "//\n".repeat(lines - 1));
    let check = || {
        source_scan_of(tree.path())
            .check()
            .expect("the fixture can be read")
    };
    tree.write("build.rs", script(801).as_bytes());
    assert_eq!(
        check(),
        [breach(
            "build.rs",
            801,
            FILE_LENGTH,
            "801 lines (limit 800)"
        )]
    );
    tree.write("build.rs", script(800).as_bytes());
    assert_eq!(check(), [] as [Breach; 0]);
}

/// The TSV catalogues are part of the encoding scan, also in folders below
/// `data/`. Fails when `tsv` leaves the extensions of the data scan.
#[test]
fn the_data_scan_reads_the_tsv_files() {
    let files = data_scan_of(crate_dir())
        .walk()
        .expect("the data files can be read");
    for shipped in [
        "data/provenance/catalogues-v1.tsv",
        "data/provenance/distribution-v1.tsv",
        "data/provenance/spectra-v1.tsv",
    ] {
        assert!(
            files.iter().any(|file| file.path == shipped),
            "the data scan misses {shipped}"
        );
    }

    let tree = Tree::new("tsv");
    tree.write("data/provenance/clean.tsv", b"a\tb\r\nc\td\r\n");
    tree.write("data/plain.toml", b"a = 1\n");
    tree.write("data/outside.bin", b"\xEF\xBB\xBFa\rb");
    assert_eq!(data_encoding_breaches(tree.path()), [] as [Breach; 0]);
    tree.write("data/provenance/bom.tsv", b"\xEF\xBB\xBFa\tb\n");
    tree.write("data/provenance/cr.tsv", b"a\rb\n");
    tree.write("data/provenance/mixed.tsv", b"a\r\nb\n");
    assert_eq!(
        data_encoding_breaches(tree.path()),
        [
            breach("data/provenance/bom.tsv", 1, ENCODING, "byte order mark"),
            breach(
                "data/provenance/cr.tsv",
                1,
                ENCODING,
                "lone carriage return (CR without LF)"
            ),
            breach(
                "data/provenance/mixed.tsv",
                2,
                ENCODING,
                "mixed line endings (CRLF and LF)"
            ),
        ]
    );
}

/// The Greek-letter entry of `body_color.rs` allows that
/// word only. Fails when an entry covers a whole line that holds its term.
#[test]
fn the_greek_letter_entry_hides_no_second_term_on_its_line() {
    const PATH: &str = "src/color/body_color.rs";
    let greek = allow_wording::STATUS_WORD;
    let other = concat!("train", "er");
    let (machine, learning) = ("machine", "learning");
    let entry: Vec<AllowFile> = allow_wording::FILES
        .iter()
        .filter(|entry| entry.path == PATH && entry.term == greek)
        .copied()
        .collect();
    assert_eq!(entry.len(), 1, "body_color.rs has one Greek-letter entry");
    let breaches = |text: &str| -> Vec<Breach> {
        check_source(PATH, text.as_bytes(), &Rules::DEFAULT)
            .into_iter()
            .filter(|breach| breach.rule == WORDING)
            .collect()
    };
    let problems = |text: &str| evaluate_with_files(&breaches(text), &[], &entry);

    for allowed in [
        format!("/// The {greek} ray.\n"),
        format!("/// The {greek} ray and the {greek} axis.\nfn f() {{}}\n/// {greek} again.\n"),
    ] {
        assert_eq!(problems(&allowed), [] as [String; 0], "{allowed}");
        assert_ne!(
            evaluate_with_files(&breaches(&allowed), &[], &[]),
            [] as [String; 0],
            "without the entry the line is a breach"
        );
    }
    for hidden in [
        format!("/// The {greek} ray of the {other}.\n"),
        format!("/// The {greek} ray, and {machine}\n/// {learning}.\n"),
    ] {
        let found = problems(&hidden);
        assert_eq!(found.len(), 1, "{hidden}: {found:?}");
        assert!(
            found[0].starts_with(&format!("{PATH}:1: WORDING:")),
            "{found:?}"
        );
    }
    let decoy = format!("/// The {greek}max {other}.\n");
    let found = problems(&decoy);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[0].starts_with(&format!("{PATH}:1: WORDING:")),
        "{found:?}"
    );
    assert_eq!(
        found[1],
        format!("allow-list entry matches no breach: {PATH}: WORDING: {greek} (file scope)")
    );
}
