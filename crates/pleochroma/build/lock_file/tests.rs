use super::resolve;
use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const PACKAGE_VERSION: &str = "1.2.3";
const MANIFEST: &str = r#"
[package]
name = "pleochroma"
version = "1.2.3"

[dependencies]
glam = ">=0.29, <0.35"
wgpu = { version = "31", optional = true }

[features]
gpu = ["dep:wgpu"]
"#;
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";
const MIRROR: &str = "registry+https://example.invalid/index";
const CHECKSUM: &str = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";
const OTHER_SUM: &str = "bcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789a";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "pleochroma-lock-resolution-{}-{id}",
            std::process::id()
        ));
        fs::create_dir(&root).expect("create isolated resolver fixture");
        Self(root)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().expect("fixture parent"))
            .expect("create fixture directory");
        fs::write(path, text).expect("write fixture input");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("remove isolated resolver fixture");
    }
}

fn lock(edge: &str, packages: &str) -> String {
    format!(
        "version = 4\n\
         [[package]]\nname = \"pleochroma\"\nversion = \"{PACKAGE_VERSION}\"\n\
         dependencies = [\"{edge}\"]\n{packages}"
    )
}

fn package(name: &str, version: &str, source: Option<(&str, &str)>) -> String {
    let source = source.map_or_else(String::new, |(url, checksum)| {
        format!("source = \"{url}\"\nchecksum = \"{checksum}\"\n")
    });
    format!("[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n{source}")
}

fn glam_record(dir: &Path) -> Option<String> {
    resolve(dir)
        .selected(PACKAGE_VERSION, "glam")?
        .verified_record()
}

fn expected_record(name: &str, version: &str, source: &str, checksum: &str) -> String {
    format!("cargo-lock-dependency-v1\0{name}\0{version}\0{source}\0{checksum}\0")
}

#[test]
fn the_governing_workspace_ignores_a_stale_member_lock_and_tracks_its_own_inputs() {
    let fixture = Fixture::new();
    let member = "crates/pleochroma";
    let workspace_manifest = "[workspace]\nmembers = [\"crates/*\"]\n";
    fixture.write("Cargo.toml", workspace_manifest);
    fixture.write(&format!("{member}/Cargo.toml"), MANIFEST);
    let recent = package("glam", "0.34.1", Some((CRATES_IO, CHECKSUM)));
    let old = package("glam", "0.29.2", Some((CRATES_IO, OTHER_SUM)));
    fixture.write("Cargo.lock", &lock("glam", &recent));
    fixture.write(&format!("{member}/Cargo.lock"), &lock("glam", &old));

    let dir = fixture.0.join(member);
    let resolution = resolve(&dir);
    assert_eq!(resolution.lock_path, Some(fixture.0.join("Cargo.lock")));
    assert_eq!(
        resolution.inputs,
        [
            dir.join("Cargo.toml"),
            fixture.0.join("Cargo.toml"),
            fixture.0.join("Cargo.lock")
        ]
        .into_iter()
        .collect()
    );
    assert_eq!(
        glam_record(&dir),
        Some(expected_record("glam", "0.34.1", CRATES_IO, CHECKSUM))
    );

    fixture.write(
        "Cargo.toml",
        &format!("{workspace_manifest}exclude = [\"{member}\"]\n"),
    );
    let standalone = resolve(&dir);
    assert_eq!(standalone.lock_path, Some(dir.join("Cargo.lock")));
    assert!(standalone.inputs.contains(&dir.join("Cargo.lock")));
    assert!(standalone.inputs.contains(&fixture.0.join("Cargo.toml")));
    assert_eq!(
        glam_record(&dir),
        Some(expected_record("glam", "0.29.2", CRATES_IO, OTHER_SUM))
    );
}

#[test]
fn the_governing_requirement_can_change_without_changing_the_locked_identity() {
    let fixture = Fixture::new();
    let member = MANIFEST.replace("glam = \">=0.29, <0.35\"", "glam = { workspace = true }");
    fixture.write("crate/Cargo.toml", &member);
    fixture.write(
        "Cargo.lock",
        &lock(
            "glam",
            &package("glam", "0.34.1", Some((CRATES_IO, CHECKSUM))),
        ),
    );
    let dir = fixture.0.join("crate");
    let expected = expected_record("glam", "0.34.1", CRATES_IO, CHECKSUM);
    for requirement in ["=0.34.1", "0.34"] {
        fixture.write(
            "Cargo.toml",
            &format!(
                "[workspace]\nmembers = [\"crate\"]\n[workspace.dependencies]\nglam = \"{requirement}\"\n"
            ),
        );
        let resolution = resolve(&dir);
        assert_eq!(resolution.dependency_requirement("glam"), Some(requirement));
        assert_eq!(glam_record(&dir).as_deref(), Some(expected.as_str()));
    }
}

#[test]
fn an_explicit_workspace_takes_precedence_over_the_closest_lock() {
    let fixture = Fixture::new();
    fixture.write(
        "outer/crate/Cargo.toml",
        &MANIFEST.replace("[package]", "[package]\nworkspace = \"../../owner\""),
    );
    fixture.write("outer/Cargo.toml", "[workspace]\nmembers = []\n");
    fixture.write(
        "owner/Cargo.toml",
        "[workspace]\nmembers = [\"../outer/crate\"]\n",
    );
    fixture.write(
        "outer/Cargo.lock",
        &lock("glam", &package("glam", "0.29.2", None)),
    );
    fixture.write(
        "owner/Cargo.lock",
        &lock(
            "glam",
            &package("glam", "0.34.1", Some((CRATES_IO, CHECKSUM))),
        ),
    );
    let dir = fixture.0.join("outer/crate");
    let resolution = resolve(&dir);
    let lock_path = fixture.0.join("owner/Cargo.lock");
    assert_eq!(resolution.lock_path, Some(lock_path.clone()));
    assert!(resolution.inputs.contains(&lock_path));
    assert!(
        resolution
            .inputs
            .contains(&fixture.0.join("owner/Cargo.toml"))
    );
    assert_eq!(
        glam_record(&dir),
        Some(expected_record("glam", "0.34.1", CRATES_IO, CHECKSUM))
    );

    fixture.write(
        "owner/Cargo.toml",
        "[package]\nname = \"unrelated\"\nversion = \"1.0.0\"\n",
    );
    assert!(glam_record(&dir).is_none());
}

#[test]
fn only_the_selected_package_id_and_checksum_change_the_verified_record() {
    let fixture = Fixture::new();
    fixture.write("Cargo.toml", MANIFEST);
    let old = package("glam", "0.29.2", Some((CRATES_IO, OTHER_SUM)));
    let selected = package("glam", "0.34.1", Some((CRATES_IO, CHECKSUM)));
    let mirror = package("glam", "0.34.1", Some((MIRROR, CHECKSUM)));
    let source = format!("glam 0.34.1 ({CRATES_IO})");
    let expected = expected_record("glam", "0.34.1", CRATES_IO, CHECKSUM);
    for packages in [
        format!("{old}{selected}{mirror}"),
        format!("{mirror}{selected}{old}"),
        format!("{selected}{mirror}{}", old.replace("0.29.2", "0.30.0")),
    ] {
        fixture.write("Cargo.lock", &lock(&source, &packages));
        assert_eq!(glam_record(&fixture.0).as_deref(), Some(expected.as_str()));
    }

    fixture.write(
        "Cargo.lock",
        &lock("glam 0.29.2", &format!("{selected}{old}{mirror}")),
    );
    assert_eq!(
        glam_record(&fixture.0),
        Some(expected_record("glam", "0.29.2", CRATES_IO, OTHER_SUM))
    );

    let resourced = format!("glam 0.34.1 ({MIRROR})");
    fixture.write(
        "Cargo.lock",
        &lock(&resourced, &format!("{selected}{old}{mirror}")),
    );
    assert_eq!(
        glam_record(&fixture.0),
        Some(expected_record("glam", "0.34.1", MIRROR, CHECKSUM))
    );

    let changed = selected.replace(CHECKSUM, OTHER_SUM);
    fixture.write(
        "Cargo.lock",
        &lock(&source, &format!("{changed}{old}{mirror}")),
    );
    assert_eq!(
        glam_record(&fixture.0),
        Some(expected_record("glam", "0.34.1", CRATES_IO, OTHER_SUM))
    );
}

#[test]
fn git_patches_carry_the_precise_revision_and_path_patches_are_unverified() {
    let fixture = Fixture::new();
    let git = "https://example.invalid/glam";
    let source = format!("git+{git}?rev={COMMIT}");
    let precise = format!("{source}#{COMMIT}");
    fixture.write(
        "Cargo.toml",
        &format!(
            "{MANIFEST}\n[patch.crates-io]\nglam = {{ git = \"{git}\", rev = \"{COMMIT}\" }}\n"
        ),
    );
    let mut patched = package("glam", "0.34.1", None);
    writeln!(patched, "source = \"{precise}\"").expect("writing to a String cannot fail");
    let registry = package("glam", "0.34.1", Some((CRATES_IO, CHECKSUM)));
    fixture.write(
        "Cargo.lock",
        &lock(
            &format!("glam 0.34.1 ({source})"),
            &format!("{registry}{patched}"),
        ),
    );
    assert_eq!(
        glam_record(&fixture.0),
        Some(expected_record("glam", "0.34.1", &precise, ""))
    );

    fixture.write(
        "Cargo.toml",
        &format!("{MANIFEST}\n[patch.crates-io]\nglam = {{ path = \"vendor/glam\" }}\n"),
    );
    fixture.write(
        "vendor/glam/Cargo.toml",
        "[package]\nname = \"glam\"\nversion = \"0.34.1\"\n",
    );
    fixture.write(
        "Cargo.lock",
        &lock("glam", &package("glam", "0.34.1", None)),
    );
    let resolution = resolve(&fixture.0);
    let selected = resolution
        .selected(PACKAGE_VERSION, "glam")
        .expect("the selected local patch has a version");
    assert_eq!(selected.version, "0.34.1");
    assert!(selected.verified_record().is_none());
}

#[test]
fn absent_ambiguous_and_malformed_lock_evidence_fails_closed() {
    let fixture = Fixture::new();
    fixture.write("Cargo.toml", MANIFEST);
    assert!(glam_record(&fixture.0).is_none());
    let selected = package("glam", "0.34.1", Some((CRATES_IO, CHECKSUM)));
    let mirror = package("glam", "0.34.1", Some((MIRROR, CHECKSUM)));
    for bad in [
        "invalid Cargo.lock".to_owned(),
        lock("glam", &selected).replace("version = 4", "version = 99"),
        lock("glam", "").replace("name = \"pleochroma\"", ""),
        lock("glam", &selected).replace(PACKAGE_VERSION, "1.2.4"),
        lock("toml", &selected),
        lock("glam", ""),
        lock("glam", &format!("{selected}{mirror}")),
        lock("glam 0.34.1", &format!("{selected}{mirror}")),
        lock(
            "glam 0.34.1 (registry+https://unknown.invalid/index)",
            &selected,
        ),
        lock("glam 0.34.1 (registry+)", &selected),
        lock("glam 0.34.1 trailing", &selected),
        lock("glam\", \"glam 0.34.1", &selected),
        lock("glam", &selected).replace("0.34.1", "0.34.1+"),
        lock("glam", &selected).replace("0.34.1", "0.034.1"),
        lock("glam", &selected).replace(CHECKSUM, "bad checksum"),
        lock("glam", &selected).replace(CRATES_IO, "registry+https://"),
        lock("glam", &selected).replace(CRATES_IO, "git+https://example.invalid/glam"),
    ] {
        fixture.write("Cargo.lock", &bad);
        assert!(glam_record(&fixture.0).is_none(), "{bad}");
    }
    let same_version_registry_owner =
        package("pleochroma", PACKAGE_VERSION, Some((CRATES_IO, CHECKSUM)));
    let older_owner = package("pleochroma", "1.2.2", None);
    let other_owners = format!("{selected}{same_version_registry_owner}{older_owner}");
    fixture.write("Cargo.lock", &lock("glam", &other_owners));
    assert_eq!(
        glam_record(&fixture.0),
        Some(expected_record("glam", "0.34.1", CRATES_IO, CHECKSUM))
    );

    let duplicate = package("pleochroma", PACKAGE_VERSION, None);
    fixture.write(
        "Cargo.lock",
        &lock("glam", &format!("{other_owners}{duplicate}")),
    );
    assert!(glam_record(&fixture.0).is_none());
}

#[test]
fn gpu_dependency_records_work_without_sources_or_a_registry_layout() {
    let fixture = Fixture::new();
    fixture.write("Cargo.toml", MANIFEST);
    let older = package("wgpu", "30.0.2", Some((CRATES_IO, OTHER_SUM)));
    let selected = package("wgpu", "31.0.1", Some((CRATES_IO, CHECKSUM)));
    let other = package("wgpu", "31.0.1", Some((MIRROR, OTHER_SUM)));
    fixture.write(
        "Cargo.lock",
        &lock(
            &format!("wgpu 31.0.1 ({CRATES_IO})"),
            &format!("{older}{other}{selected}"),
        ),
    );

    let check_selection = || {
        let resolution = resolve(&fixture.0);
        let wgpu = resolution
            .selected(PACKAGE_VERSION, "wgpu")
            .expect("direct wgpu edge");
        assert_eq!(wgpu.version, "31.0.1");
        assert_eq!(
            wgpu.verified_record(),
            Some(expected_record("wgpu", "31.0.1", CRATES_IO, CHECKSUM))
        );
    };
    check_selection();

    fixture.write(
        ".cargo/config.toml",
        "[source.crates-io]\nreplace-with = \"vendored\"\n[source.vendored]\ndirectory = \"vendor\"\n",
    );
    check_selection();

    fixture.write(
        "Cargo.lock",
        &lock("wgpu", &package("wgpu", "31.0.1", None)),
    );
    let resolution = resolve(&fixture.0);
    let wgpu = resolution
        .selected(PACKAGE_VERSION, "wgpu")
        .expect("local wgpu version");
    assert_eq!(wgpu.version, "31.0.1");
    assert!(wgpu.verified_record().is_none());
}
