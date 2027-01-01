//! The root `.gitignore` hides no source folder of a workspace member.
//!
//! A pattern without a leading slash matches at every depth, so the name of an output folder
//! (`build`, `work`, `target`) also matches a module folder of that name, and git never offers a
//! new file below it for a commit. A source folder is a folder with `.rs`, `.slint` or `.wgsl`
//! files at or below `SOURCE_ROOTS` of a member.
//!
//! The matcher reads the pattern forms the file uses: comments, `!` negations, a trailing slash,
//! a leading or inner slash (anchored at the root), `*` within a name and `**` for any number of
//! folders. Any other wildcard fails the test, so that it is taught here first. It answers for
//! folders only, for which a trailing slash changes nothing.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use pleochroma_rules::workspace_members;

/// The folders of a member whose content is source.
const SOURCE_ROOTS: [&str; 6] = ["src", "tests", "examples", "benches", "ui", "build"];

const SOURCE_EXTENSIONS: [&str; 3] = ["rs", "slint", "wgsl"];

/// One pattern line.
struct Pattern<'a> {
    line: &'a str,
    negated: bool,
    /// The names from the root down; `**` stands for any number of them.
    segments: Vec<&'a str>,
}

fn parse(text: &str) -> Vec<Pattern<'_>> {
    text.lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            assert!(
                !line.contains(['?', '[', '\\']),
                "`{line}`: the matcher of this test does not read this form"
            );
            let negated = line.starts_with('!');
            let body = line.strip_prefix('!').unwrap_or(line);
            let body = body.strip_suffix('/').unwrap_or(body);
            let mut segments: Vec<&str> = body.trim_start_matches('/').split('/').collect();
            if !body.contains('/') {
                segments.insert(0, "**");
            }
            Pattern {
                line,
                negated,
                segments,
            }
        })
        .collect()
}

fn name_matches(glob: &str, name: &str) -> bool {
    let Some((head, rest)) = glob.split_once('*') else {
        return glob == name;
    };
    name.strip_prefix(head).is_some_and(|tail| {
        (0..=tail.len())
            .filter(|&at| tail.is_char_boundary(at))
            .any(|at| name_matches(rest, &tail[at..]))
    })
}

fn segments_match(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        // At the end of a pattern `**` means everything inside, not the folder itself.
        Some((&"**", [])) => !path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|at| segments_match(rest, &path[at..])),
        Some((first, rest)) => path
            .split_first()
            .is_some_and(|(name, tail)| name_matches(first, name) && segments_match(rest, tail)),
    }
}

/// The line that makes git ignore `folder`, a path from the root with `/` as separator.
///
/// The last matching line decides for each folder on the way down, and nothing below an ignored
/// folder can be taken back.
fn hidden_by<'a>(patterns: &[Pattern<'a>], folder: &str) -> Option<&'a str> {
    let names: Vec<&str> = folder.split('/').collect();
    (1..=names.len()).find_map(|depth| {
        patterns
            .iter()
            .rev()
            .find(|pattern| segments_match(&pattern.segments, &names[..depth]))
            .filter(|pattern| !pattern.negated)
            .map(|pattern| pattern.line)
    })
}

/// Adds `name` and every folder below it that holds a source file.
fn collect_source_folders(dir: &Path, name: &str, found: &mut BTreeSet<String>) {
    for entry in fs::read_dir(dir).expect("a source folder can be listed") {
        let entry = entry.expect("a readable folder entry");
        let child = entry.file_name().to_string_lossy().into_owned();
        if child.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if entry.file_type().expect("the entry has a type").is_dir() {
            collect_source_folders(&path, &format!("{name}/{child}"), found);
        } else if path
            .extension()
            .is_some_and(|ext| SOURCE_EXTENSIONS.iter().any(|known| ext == *known))
        {
            found.insert(name.to_owned());
        }
    }
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn root_gitignore() -> String {
    fs::read_to_string(workspace().join(".gitignore")).expect("the root .gitignore")
}

#[test]
fn no_source_folder_of_a_member_is_hidden_from_git() {
    let root = workspace();
    let members = workspace_members(&root).expect("the root manifest lists its members");
    let mut folders = BTreeSet::new();
    for member in &members {
        for source_root in SOURCE_ROOTS {
            let name = format!("{member}/{source_root}");
            let dir = root.join(&name);
            if dir.is_dir() {
                collect_source_folders(&dir, &name, &mut folders);
            }
        }
    }
    for expected in ["crates/pleochroma/build", "apps/pleochroma-worker/src/certs"] {
        assert!(folders.contains(expected), "the walk misses {expected}");
    }

    let text = root_gitignore();
    let patterns = parse(&text);
    let hidden: Vec<String> = folders
        .iter()
        .filter_map(|folder| {
            hidden_by(&patterns, folder).map(|line| format!("{folder} (by `{line}`)"))
        })
        .collect();
    assert_eq!(hidden, [] as [String; 0], "git ignores these source folders");
}

#[test]
fn output_folders_and_certificate_folders_stay_ignored() {
    let text = root_gitignore();
    let patterns = parse(&text);
    for folder in [
        "target",
        "target/debug/build/x/out",
        "work",
        "exports",
        "videos",
        "apps/pleochroma-web/dist",
        "apps/pleochroma-mobile-android/android/app/build",
        "private/apps/x/target",
        "certs",
        "apps/pleochroma-cut/src/certs",
        "apps/pleochroma-cut/tests/work/certs",
        "apps/pleochroma-worker/tests/.mcp_certs",
        "apps/pleochroma-cut/scripts/ui_fixtures/__pycache__",
        "apps/pleochroma-cut/tests/__pycache__",
    ] {
        assert!(hidden_by(&patterns, folder).is_some(), "{folder} is visible");
    }
}

/// The macOS workflow and the trainer's build script run cargo with `--locked`, which stops
/// without a committed `Cargo.lock`. The lock file of a local tool stays out of git. These paths
/// are files; no pattern with a trailing slash matches them, so the matcher answers for them too.
#[test]
fn the_cargo_lock_files_are_visible_to_git() {
    let text = root_gitignore();
    let patterns = parse(&text);
    for lock in [
        "Cargo.lock",
        "apps/pleochroma-trainer/Cargo.lock",
        "crates/pleochroma-ai/Cargo.lock",
    ] {
        assert_eq!(hidden_by(&patterns, lock), None, "git ignores {lock}");
    }
    assert!(hidden_by(&patterns, ".server.toml.mcp-config.lock").is_some());
}

/// The READMEs and the manual link to the pictures in the root `assets` folder.
#[test]
fn the_pictures_of_the_readmes_are_visible_to_git() {
    let text = root_gitignore();
    let patterns = parse(&text);
    for picture in ["assets/main.png", "assets/mobile/phone_library.png"] {
        assert_eq!(hidden_by(&patterns, picture), None, "git ignores {picture}");
    }
}

#[test]
fn the_matcher_reads_the_pattern_forms_of_the_file() {
    let patterns = parse(
        "# a comment\n\n/bin\nbuild\nwork\nlogs/*\nout/render\npkg-*\n**/*.swp\n\
         !**/src/**/\ncerts\n!apps/w/src/certs/\n!crates/c/build/\n",
    );
    let cases: [(&str, Option<&str>); 18] = [
        // A hidden folder, at the root and at depth.
        ("work", Some("work")),
        ("apps/a/tests/work", Some("work")),
        // Excepted folders.
        ("apps/w/src/certs", None),
        ("apps/a/src/certs", Some("certs")),
        ("crates/c/build", None),
        ("apps/a/src/deep/work", None),
        ("src/work", None),
        // Anchored patterns.
        ("bin", Some("/bin")),
        ("apps/a/src/bin", None),
        ("out/render", Some("out/render")),
        ("apps/out/render", None),
        ("logs/run", Some("logs/*")),
        ("logs", None),
        // Below an ignored folder nothing comes back.
        ("build/src/work", Some("build")),
        ("logs/run/src/a", Some("logs/*")),
        // `*` within a name, and `**` before it.
        ("a/pkg-1", Some("pkg-*")),
        ("a/b.swp", Some("**/*.swp")),
        ("a/pkg", None),
    ];
    for (folder, expected) in cases {
        assert_eq!(hidden_by(&patterns, folder), expected, "{folder}");
    }
}
