//! Source facts of the documentation and wording of the training script, the build modules and
//! the sorted kernels. Each test reads the text
//! of the file that settles one point; the points with behaviour have behaviour tests beside
//! their code (named in each doc line). Paths are relative to the workspace root; only files of
//! this crate and the workspace folders docs/ and scripts/ are read.

use std::path::PathBuf;

/// The text of a workspace file, with CRLF folded to LF.
fn source(path: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let full = root.join(path);
    std::fs::read_to_string(&full)
        .unwrap_or_else(|e| panic!("reading {}: {e}", full.display()))
        .replace("\r\n", "\n")
}

/// The text from the first occurrence of `marker` to the end of the file.
fn after<'a>(text: &'a str, marker: &str) -> &'a str {
    let at = text
        .find(marker)
        .unwrap_or_else(|| panic!("`{marker}` is missing"));
    &text[at..]
}

/// The text of the item that starts at `marker` and ends at the first `"\n}\n"` after it.
fn item<'a>(text: &'a str, marker: &str) -> &'a str {
    let body = after(text, marker);
    &body[..body.find("\n}\n").map_or(body.len(), |end| end + 3)]
}

/// The stages `pgo_train` runs: the names of its `pgo_train: [NAME] stage done` lines.
fn registered_stages(main: &str) -> Vec<&str> {
    main.split("\"pgo_train: [")
        .skip(1)
        .filter_map(|rest| rest.split_once("] "))
        .filter(|(_, tail)| tail.trim_start().starts_with("stage done"))
        .map(|(name, _)| name)
        .collect()
}

/// The entries of the PGO script's stage list, the text from `Stages:` to the sentence about
/// the GPU stage, without the parenthesised notes.
fn documented_stages(script: &str) -> Vec<String> {
    let flat = script.split_whitespace().collect::<Vec<_>>().join(" ");
    let list = after(&flat, "Stages:")
        .strip_prefix("Stages:")
        .and_then(|rest| rest.split_once("GPU only under the `gpu` tier"))
        .expect("the stage list ends with the sentence about the GPU stage")
        .0;
    let mut depth = 0_usize;
    let bare: String = list
        .chars()
        .filter(|&ch| {
            if ch == '(' {
                depth += 1;
            }
            let outside = depth == 0;
            if ch == ')' {
                depth = depth.saturating_sub(1);
            }
            outside
        })
        .collect();
    bare.replace("then one compact stage per further app path:", ",")
        .split([',', ';'])
        .map(|entry| entry.trim().trim_end_matches('.').to_owned())
        .filter(|entry| !entry.is_empty())
        .collect()
}

/// Every difference between the script's stage list and the stages `pgo_train` runs. The GPU
/// stage has its own sentence after the list.
fn stage_list_problems(script: &str, main: &str) -> Vec<String> {
    let run = registered_stages(main);
    let listed = documented_stages(script);
    let mut problems = Vec::new();
    for stage in run.iter().filter(|stage| **stage != "gpu") {
        if !listed.iter().any(|entry| entry == stage) {
            problems.push(format!("missing from the list: {stage}"));
        }
    }
    for (index, entry) in listed.iter().enumerate() {
        if !run.contains(&entry.as_str()) {
            problems.push(format!("listed but not run: {entry}"));
        }
        if listed[..index].contains(entry) {
            problems.push(format!("listed twice: {entry}"));
        }
    }
    problems
}

/// The stage list of the PGO script holds exactly
/// the stages `pgo_train` runs. Fails when an entry leaves the list, although its word still
/// stands elsewhere in the script.
#[test]
fn the_pgo_script_names_every_training_stage() {
    let script = source("scripts/pgo-build.ps1");
    let main = source("crates/pleochroma/examples/pgo_train/main.rs");
    let run = registered_stages(&main);
    for stage in ["tracer", "branching", "ray", "image", "gpu"] {
        assert!(
            run.contains(&stage),
            "main.rs has no stage {stage}: {run:?}"
        );
    }
    assert_eq!(stage_list_problems(&script, &main), [] as [String; 0]);

    let flat = script.split_whitespace().collect::<Vec<_>>().join(" ");
    let mutated = |from: &str, to: &str| {
        assert_eq!(flat.matches(from).count(), 1, "{from}");
        stage_list_problems(&flat.replace(from, to), &main)
    };
    // The function name and the codec text keep the two words in the script.
    assert!(flat.contains("trace_spectral_ray") && flat.contains("image codecs"));
    assert_eq!(
        mutated("ray (the Ray-Traced engine), ", ""),
        ["missing from the list: ray"]
    );
    assert_eq!(
        mutated("tables, image;", "tables;"),
        ["missing from the list: image"]
    );
    assert_eq!(
        mutated("tables, image;", "tables, images;"),
        ["missing from the list: image", "listed but not run: images"]
    );
    assert_eq!(
        mutated("tables, image;", "tables, image, tables;"),
        ["listed twice: tables"]
    );
    assert_eq!(
        mutated("tables, image;", "tables , image."),
        [] as [String; 0]
    );
}

/// `pgo_train` ends its run with the exit rule fed by the refused-scene counter that
/// `skip` raises, and the refusing stages go through `skip` (the exit rule itself is tested in
/// `tests/pgo_training_run.rs`).
#[test]
fn the_pgo_run_exits_through_the_refused_scene_counter() {
    let main = source("crates/pleochroma/examples/pgo_train/main.rs");
    let at = after(&main, "let skipped = skipped_scenes();");
    assert!(
        at.contains("let code = exit_code(skipped);"),
        "the counter feeds the rule"
    );
    assert!(
        at.contains("std::process::exit(code);"),
        "a failing code ends the process"
    );
    let paths = source("crates/pleochroma/examples/pgo_train/stages_paths.rs");
    assert!(
        item(&paths, "fn skip(").contains("SKIPPED_SCENES.fetch_add(1"),
        "skip counts the scene"
    );
}

/// Every module of the `pleochroma-build` crate, which `build.rs` uses, has its file
/// in `build/` (declared in `build/lib.rs`), so the directory travels with the script, and
/// `build.rs` itself declares no module through a `#[path]`. The WGSL substitutions are exercised
/// by the build fixture tests.
#[test]
fn build_rs_modules_live_in_the_build_directory() {
    let script = source("crates/pleochroma/build.rs");
    assert!(
        !script.contains("#[path"),
        "build.rs declares a module through a #[path]"
    );
    assert!(script.contains("use pleochroma_build::"));
    let root = source("crates/pleochroma/build/lib.rs");
    let mut found = 0;
    for line in root.lines().filter(|l| l.starts_with("pub mod ")) {
        let name = line.trim_start_matches("pub mod ").trim_end_matches(';');
        let _ = source(&format!("crates/pleochroma/build/{name}.rs"));
        found += 1;
    }
    assert!(
        found >= 5,
        "build/lib.rs declares the build modules from build/: {found}"
    );
}

/// Every imported type or constant of `sorted.rs` and
/// `sorted_plan.rs` is used in the file, so a plain `gpu` build has no unused import there.
#[test]
fn the_sorted_kernel_files_use_what_they_import() {
    for path in [
        "crates/pleochroma/src/renderer/gpu/frame/sorted.rs",
        "crates/pleochroma/src/renderer/gpu/frame/sorted_plan.rs",
    ] {
        let text = source(path);
        let mut uses = String::new();
        let mut rest = String::new();
        let mut in_use = false;
        for line in text.lines() {
            if line.starts_with("use ") || line.starts_with("pub use ") {
                in_use = true;
            }
            let target = if in_use { &mut uses } else { &mut rest };
            target.push_str(line);
            target.push('\n');
            if in_use && line.contains(';') {
                in_use = false;
            }
        }
        let names: Vec<&str> = uses
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|word| word.chars().next().is_some_and(char::is_uppercase))
            .collect();
        for name in names {
            let referenced = rest
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|word| word == name);
            assert!(referenced, "{path} imports {name} and never uses it");
        }
    }
}

/// The module doc of `delta_tracking` says the GPU follows fewer collisions than the
/// CPU cap and declines such a structure, the GPU doc names the decline, and the direct renderer
/// path asks the same question as the backend.
#[test]
fn the_bragg_collision_cap_difference_is_documented_and_gated_on_every_gpu_path() {
    let doc = source("crates/pleochroma/src/optics/raytracer/scattering/delta_tracking.rs");
    assert!(doc.contains("`gpu_backend::bragg_exceeds_gpu_cap`"));
    assert!(source("crates/pleochroma/docs/gpu.md").contains("structure too dense for the GPU"));
    let direct = source("crates/pleochroma/src/renderer/gpu/frame/accumulate.rs");
    let bounds = item(&direct, "pub(super) fn check_dispatch_bounds(");
    assert!(bounds.contains("admission::admit("));
    assert!(bounds.contains("request.interior_extent"));
    let admission = source("crates/pleochroma/src/renderer/gpu_backend/admission.rs");
    let admit = item(&admission, "pub fn admit(");
    assert!(admit.contains("InteriorExtent::for_planes("));
    assert!(admit.contains("bragg_exceeds_gpu_cap("));
}
