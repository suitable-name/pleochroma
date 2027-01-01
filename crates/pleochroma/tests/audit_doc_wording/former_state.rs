//! No comment compares the code with a former state, in the listed places and in the whole
//! crate. Pure text checks.

use std::{
    fs,
    path::{Path, PathBuf},
};

fn read(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .replace("\r\n", "\n")
}

/// The text from the first `start` to the next `end` after it (`end` excluded). Panics when
/// either is missing.
fn section<'a>(source: &'a str, start: &str, end: &str) -> &'a str {
    let from = source
        .find(start)
        .unwrap_or_else(|| panic!("no `{start}` in the file"));
    let rest = &source[from..];
    let to = rest
        .find(end)
        .unwrap_or_else(|| panic!("no `{end}` after `{start}`"));
    &rest[..to]
}

/// The text with the comment marker of every line removed (`///`, `//!`, `//`) and every run of
/// white space collapsed to one space.
fn flat(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(|line| {
            let line = line.trim();
            ["///", "//!", "//"]
                .iter()
                .find_map(|marker| line.strip_prefix(marker))
                .unwrap_or(line)
        })
        .collect();
    lines
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// One corrected comment: the file, the section that holds it, what it must say and what it must
/// not say.
struct Row {
    file: &'static str,
    start: &'static str,
    end: &'static str,
    must: &'static [&'static str],
    not: &'static [&'static str],
}

const ROWS: [Row; 7] = [
    Row {
        file: "src/renderer/shaders/transport_physics/02_biaxial_eigenmodes.wgsl",
        start: "// optics::materials::GemMaterial::biaxial_indicatrix's three principal indices",
        end: "fn biaxial_principal_indices(",
        must: &["it is the achromatic offsets: `n_alpha := n_beta - delta_beta_alpha`"],
        not: &["always used"],
    },
    Row {
        file: "src/optics/inclusions/mod.rs",
        start: "//! Oriented inclusions",
        end: "//! * [`catalogue`]",
        must: &["a material without one renders bit for bit like the plain host"],
        not: &["as before"],
    },
    Row {
        file: "src/optics/raytracer/scattering/delta_tracking.rs",
        start: "//! # Composition with the haze and the families",
        end: "//! In a zoned host",
        must: &[
            "decides the homogeneous event on its own",
            "null-collision ratios",
        ],
        not: &["as before"],
    },
    Row {
        file: "src/renderer/shaders/transport_physics/12_bragg_domains.wgsl",
        start: "// Nothing found:",
        end: "let sc = maybe_scatter_oriented(",
        must: &[
            "the homogeneous event decides on its own",
            "null-collision ratios",
        ],
        not: &["as before"],
    },
    Row {
        file: "src/optics/chromophore/fermi/tests.rs",
        start: "let pink = lab_of(",
        end: "fn the_growth_chemistry_field_is_optional_in_saved_recipes(",
        must: &["Without growth chemistry a Ti-only stone is colorless (Ti4+)."],
        not: &["as before", "legacy"],
    },
    Row {
        file: "src/optics/raytracer/environment/tests.rs",
        start: "let d65_ratio",
        end: "`sample_studio_environment`'s Daylight preset must route",
        must: &["not a relabelled blackbody"],
        not: &["no longer"],
    },
    Row {
        file: "tests/raytracer_tests/pleochroic_biaxial_wiring.rs",
        start: "fn non_biaxial_materials_render_is_pinned_bit_for_bit()",
        end: "let golden:",
        must: &[
            "The golden depends on three parts of the code:",
            "(3) The mirrored Mueller frame rotation of `polarization.rs`",
        ],
        not: &["mirror fix", "This moves", "heuristic", "Gaussian fit"],
    },
];

/// The seven listed comments state what the code does; each
/// sentence stands where the code it describes is.
#[test]
fn the_listed_comments_state_the_present() {
    for row in &ROWS {
        let source = read(row.file);
        let text = flat(section(&source, row.start, row.end));
        for must in row.must {
            assert!(
                text.contains(must),
                "{}: missing `{must}` in `{text}`",
                row.file
            );
        }
        for not in row.not {
            assert!(!text.contains(not), "{}: still says `{not}`", row.file);
        }
    }
    let fermi = read("src/optics/chromophore/fermi/tests.rs");
    assert!(!fermi.contains(concat!("now", " reachable")));
}

fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
    for entry in entries {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            walk(&path, found);
        } else if matches!(
            path.extension().and_then(|extension| extension.to_str()),
            Some("rs" | "wgsl")
        ) {
            found.push(path);
        }
    }
}

/// The comment part of a source line: the whole line when it starts with a line-comment marker,
/// else the text after the first space-slash-slash-space of a code line.
fn comment_part(line: &str) -> Option<&str> {
    if line.trim_start().starts_with("//") {
        Some(line.trim())
    } else {
        line.find(" // ").map(|at| &line[at + 4..])
    }
}

/// The text without the spans between two `delimiter` characters (delimiters included).
fn without_spans(text: &str, delimiter: char) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        if c == delimiter {
            inside = !inside;
        } else if !inside {
            out.push(c);
        }
    }
    out
}

/// No comment of the crate compares the code with a former state
/// (`as before`, `has always used`, `used to be`, `now reachable`).
#[test]
fn no_comment_of_the_crate_says_as_before_or_used_to_be() {
    let phrases = [
        concat!("as", " before"),
        concat!("always", " used"),
        concat!("used", " to be"),
        concat!("used", " to start"),
        concat!("now", " reachable"),
    ];
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for folder in ["src", "tests", "benches", "examples"] {
        walk(&root.join(folder), &mut files);
    }
    let mut hits = Vec::new();
    let mut visited = Vec::new();
    for path in &files {
        let relative = path
            .strip_prefix(root)
            .expect("a file under the crate")
            .to_string_lossy()
            .replace('\\', "/");
        let source = read(&relative);
        for (number, line) in source.lines().enumerate() {
            let Some(comment) = comment_part(line) else {
                continue;
            };
            let text = without_spans(&without_spans(comment, '"'), '`')
                .to_lowercase()
                .replace("is always used", "")
                .replace("are always used", "");
            for phrase in phrases {
                if text.contains(phrase) {
                    hits.push(format!("{relative}:{}: {}", number + 1, line.trim()));
                }
            }
        }
        visited.push(relative);
    }
    assert!(
        hits.is_empty(),
        "history wording in comments:\n{}",
        hits.join("\n")
    );
    assert!(
        visited.len() > 300,
        "only {} files were read",
        visited.len()
    );
    for floor in [
        "src/optics/inclusions/mod.rs",
        "src/renderer/shaders/transport_physics/12_bragg_domains.wgsl",
    ] {
        assert!(
            visited.iter().any(|path| path == floor),
            "{floor} was not scanned"
        );
    }
}

/// The frame and orientation sentences are worded in the present tense.
#[test]
fn the_two_history_sentences_of_the_class_state_the_present() {
    let frame = read("src/renderer/gpu/frame/mod.rs");
    let frame = flat(section(
        &frame,
        "//! [`GpuPipelineKind::Wavefront`] (selected via",
        "//! ## Buffer layout",
    ));
    assert!(frame.contains("keeps a whole warp/wavefront resident only through one bounce"));
    assert!(!frame.contains("no longer keeps"));

    let orientation = read("tests/raytracer_tests/pleochroic_orientation.rs");
    let orientation = flat(section(
        &orientation,
        "/// This test runs the off-axis ray",
        "fn tourmaline_oblique_ray_luminance_follows_the_scene_and_tells_the_axes_apart(",
    ));
    assert!(orientation.contains("This test runs the off-axis ray"));
    assert!(!orientation.contains("no longer"));
}
