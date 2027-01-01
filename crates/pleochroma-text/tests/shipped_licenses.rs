//! Facts: every packaging file that ships the font license (SIL Open Font License of Noto Sans)
//! references a file that exists in the repository, and the web app serves the licenses page its
//! Help menu opens with every text that page links to.

use std::path::{Path, PathBuf};

/// The repository root: this crate lives in `<root>/crates/pleochroma-text`.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("the repository root exists")
}

/// Reads a repository file as text.
fn read(root: &Path, relative: &str) -> String {
    let path = root.join(relative);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The first line of `text` that contains every one of `needles`.
fn line_with<'a>(text: &'a str, file: &str, needles: &[&str]) -> &'a str {
    text.lines()
        .find(|l| needles.iter().all(|n| l.contains(n)))
        .unwrap_or_else(|| panic!("{file}: no line with {needles:?}"))
}

/// The text between `open` and the next `close` in `line`.
fn between<'a>(line: &'a str, file: &str, open: &str, close: &str) -> &'a str {
    let start = line
        .find(open)
        .unwrap_or_else(|| panic!("{file}: no {open:?} in {line:?}"))
        + open.len();
    let rest = &line[start..];
    let end = rest
        .find(close)
        .unwrap_or_else(|| panic!("{file}: no {close:?} after {open:?} in {line:?}"));
    &rest[..end]
}

/// `base`/`reference` as a path, with `\` read as a separator.
fn resolved(root: &Path, base: &str, reference: &str, file: &str) -> PathBuf {
    let mut path = root.join(base);
    for part in reference.replace('\\', "/").split('/') {
        match part {
            "" | "." => {}
            ".." => assert!(path.pop(), "{file}: {reference} leaves the filesystem"),
            name => path.push(name),
        }
    }
    path
}

/// Asserts that `base`/`reference` is the existing font license of the workspace.
fn assert_exists(root: &Path, base: &str, reference: &str, file: &str) {
    let path = resolved(root, base, reference, file);
    let path = path
        .canonicalize()
        .unwrap_or_else(|e| panic!("{file}: {reference} -> {}: {e}", path.display()));
    assert!(path.is_file(), "{file}: {reference} is not a file");
    assert!(
        path.ends_with("crates/pleochroma-text/fonts/OFL.txt")
            || path.ends_with(r"crates\pleochroma-text\fonts\OFL.txt"),
        "{file}: {reference} is not the font license of the workspace: {}",
        path.display()
    );
}

/// The `WiX` `Source` is relative to the app folder, where `cargo wix` runs (the installer's own
/// `Source='wix\License.rtf'` is resolved the same way).
#[test]
fn installer_font_license_source_exists() {
    let root = repo_root();
    let file = "apps/pleochroma-cut/wix/main.wxs";
    let text = read(&root, file);
    let line = line_with(&text, file, &["Source=", "OFL.txt"]);
    let source = between(line, file, "Source='", "'");
    assert_exists(&root, "apps/pleochroma-cut", source, file);
    assert!(
        text.contains("ComponentRef Id='FontLicense'"),
        "{file}: the feature must include it"
    );
}

/// The Microsoft Store script runs from the repository root (it copies `.\msix_build` and the
/// binaries by root-relative paths), so its path is relative to the root.
#[test]
fn store_package_font_license_source_exists() {
    let root = repo_root();
    let file = "scripts/make-store-package.ps1";
    let text = read(&root, file);
    let line = line_with(&text, file, &["Copy-Item", "OFL.txt"]);
    let source = line
        .trim_start()
        .strip_prefix("Copy-Item")
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("{file}: no source in {line:?}"));
    assert_exists(&root, "", source, file);
}

/// The macOS script does `cd "$repo_root"` first, so its path is relative to the root.
#[test]
fn macos_package_font_license_source_exists() {
    let root = repo_root();
    let file = "scripts/package-macos.sh";
    let text = read(&root, file);
    assert!(
        text.contains("cd \"$repo_root\""),
        "{file}: no longer runs from the root"
    );
    let line = line_with(&text, file, &["install", "OFL.txt"]);
    let source = line
        .split_whitespace()
        .find(|w| w.ends_with("fonts/OFL.txt"))
        .unwrap_or_else(|| panic!("{file}: no source in {line:?}"));
    assert_exists(&root, "", source, file);
}

/// Trunk resolves `href` of a `copy-file` relative to the `index.html`; the page opens the
/// licenses page by its name (`LICENSES_URL` of the download code), and that page links to the
/// copied license texts by theirs.
#[test]
fn web_build_serves_the_licenses_page_and_every_text_it_links_to() {
    let root = repo_root();
    let web = "apps/pleochroma-web";
    let file = "apps/pleochroma-web/index.html";
    let text = read(&root, file);
    let copied: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("data-trunk") && line.contains("copy-file"))
        .map(|line| between(line, file, "href=\"", "\""))
        .map(|href| {
            assert!(
                resolved(&root, web, href, file).is_file(),
                "{file}: {href} is not a file"
            );
            href.rsplit(['/', '\\']).next().expect("a file name")
        })
        .collect();
    for name in ["licenses.html", "OFL.txt", "DejaVu-LICENSE.txt"] {
        assert!(copied.contains(&name), "{file}: {name} is not copied");
    }
    let ofl = line_with(&text, file, &["data-trunk", "copy-file", "OFL.txt"]);
    assert_exists(&root, web, between(ofl, file, "href=\"", "\""), file);

    let download = "apps/pleochroma-web/src/io/download.rs";
    let code = read(&root, download);
    let url_line = line_with(&code, download, &["pub const LICENSES_URL"]);
    let opened = between(url_line, download, "= \"", "\"");
    assert_eq!(opened, "licenses.html");

    let page = "apps/pleochroma-web/licenses.html";
    let html = read(&root, page);
    let links: Vec<&str> = html
        .split("href=\"")
        .skip(1)
        .filter_map(|rest| rest.split_once('"'))
        .map(|(link, _)| link)
        .collect();
    for text_name in ["OFL.txt", "DejaVu-LICENSE.txt"] {
        assert!(links.contains(&text_name), "{page}: no link to {text_name}");
    }
    for link in links {
        assert!(copied.contains(&link), "{page}: {link} is not served");
        assert!(
            !link.contains(':') && !link.starts_with('/'),
            "{page}: {link} leaves the page's own folder"
        );
    }
    let fonts = read(&root, "apps/pleochroma-web/ui/components/fonts.slint");
    let mono = between(
        line_with(&fonts, "fonts.slint", &["mono:"]),
        "fonts.slint",
        "\"",
        "\"",
    );
    assert_eq!(mono, "DejaVu Sans Mono");
    for said in [
        "Noto Sans",
        mono,
        "Copyright 2020 The Inter Project Authors",
    ] {
        assert!(html.contains(said), "{page}: does not say {said:?}");
    }
    assert!(!html.contains("<script"), "{page}: runs a script");
}

/// The text of `text` from `needle` to the next `stop`, or to the end.
fn from_until<'a>(text: &'a str, file: &str, needle: &str, stop: &str) -> &'a str {
    let start = text
        .find(needle)
        .unwrap_or_else(|| panic!("{file}: no {needle:?}"));
    let rest = &text[start..];
    // The needle itself may hold the stop word; look for the stop after it.
    let after = needle.len().min(rest.len());
    rest[after..]
        .find(stop)
        .map_or(rest, |end| &rest[..after + end])
}

/// Every `.rs` file under `folder`.
fn rust_files(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("a source folder reads") {
        let path = entry.expect("a folder entry reads").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

/// The web app's Help menu has a Licenses item that calls `open-licenses`, the model declares that
/// callback, and the Rust side of the callback opens `LICENSES_URL` (the page trunk copies,
/// checked by the test above). The web app builds natively only for its page tests, so the files
/// are read as text here.
#[test]
fn web_help_menu_licenses_item_opens_the_licenses_page() {
    let root = repo_root();
    let slint = "apps/pleochroma-web/ui/app.slint";
    let text = read(&root, slint);
    let help = from_until(&text, slint, "title: \"Help\";", "Menu {");
    let item = from_until(help, slint, "title: \"Licenses\";", "MenuItem");
    assert!(
        item.contains("AppModel.open-licenses();"),
        "{slint}: the Licenses item of the Help menu does not call open-licenses: {item:?}"
    );

    let model = "apps/pleochroma-web/ui/models/app_model.slint";
    assert!(
        read(&root, model).contains("callback open-licenses();"),
        "{model}: the callback is not declared"
    );

    let rust = "apps/pleochroma-web/src/app/callbacks.rs";
    let code = read(&root, rust);
    let handler = from_until(&code, rust, "model.on_open_licenses(", "model.on_");
    assert!(
        handler.contains("platform::out::open_tab(io::download::LICENSES_URL)"),
        "{rust}: the Licenses callback does not open the licenses page: {handler:?}"
    );

    let mut files = Vec::new();
    rust_files(&root.join("apps/pleochroma-web/src"), &mut files);
    for file in files {
        let text = std::fs::read_to_string(&file).expect("a source file reads");
        assert!(!text.contains("FONT_LICENSE_URL"), "{}", file.display());
    }
}

/// The CLI and the worker READMEs name the flag that prints the licenses, and that flag is the
/// one their parsers accept for the licenses command.
#[test]
fn cli_and_worker_readmes_name_the_flag_their_parser_accepts() {
    let root = repo_root();
    for (app, parser, program) in [
        (
            "apps/pleochroma-cli",
            "apps/pleochroma-cli/src/args.rs",
            "pleochroma-cli",
        ),
        (
            "apps/pleochroma-worker",
            "apps/pleochroma-worker/src/cli/parse.rs",
            "pleochroma-worker",
        ),
    ] {
        let readme = format!("{app}/README.md");
        let text = read(&root, &readme);
        let line = line_with(&text, &readme, &[program, "--licenses", "OFL.txt"]);
        let flag = between(line, &readme, &format!("`{program} "), "`");
        let source = read(&root, parser);
        assert!(
            source.contains(&format!("\"{flag}\" => Ok(Command::Licenses)")),
            "{parser}: does not accept {flag:?}, which {readme} names"
        );
        assert!(
            line.contains("crates/pleochroma-text/fonts/OFL.txt"),
            "{readme}: does not say where the font license file is"
        );
    }
}

/// The web README says where the license is (the menu item and the file) and the file it names
/// is the one the build serves; the cut README names the three packages, and each of their
/// packaging files carries the license file; the Android README names the Licenses page and the
/// compiled-in text, and the page and the About entry exist.
#[test]
fn web_cut_and_android_readmes_say_where_the_license_is() {
    let root = repo_root();

    let web = "apps/pleochroma-web/README.md";
    let text = read(&root, web);
    let line = line_with(
        &text,
        web,
        &["Help > Licenses", "OFL.txt", "DejaVu-LICENSE.txt"],
    );
    assert!(
        line.contains("crates/pleochroma-text/fonts/OFL.txt"),
        "{web}"
    );

    let cut = "apps/pleochroma-cut/README.md";
    let text = read(&root, cut);
    let line = line_with(&text, cut, &["OFL.txt", "installer", "Store"]);
    for (word, packaging) in [
        ("Windows installer", "apps/pleochroma-cut/wix/main.wxs"),
        ("macOS app", "scripts/package-macos.sh"),
        ("Microsoft Store package", "scripts/make-store-package.ps1"),
    ] {
        assert!(line.contains(word), "{cut}: does not name the {word}");
        assert!(
            read(&root, packaging).contains("OFL.txt"),
            "{packaging}: the {word} does not carry the license"
        );
    }

    let android = "apps/pleochroma-mobile-android/README.md";
    let text = read(&root, android);
    assert!(
        text.contains("\n## Licenses\n"),
        "{android}: no Licenses section"
    );
    let line = line_with(&text, android, &["More > About > Licenses", "LICENSE_TEXT"]);
    assert!(
        line.contains("crates/pleochroma-text/fonts/OFL.txt"),
        "{android}"
    );
    let page = "apps/pleochroma-mobile-android/ui/pages/licenses.slint";
    assert!(
        read(&root, page).contains("About.font-license"),
        "{page}: the page does not show the font license"
    );
    let about = "apps/pleochroma-mobile-android/ui/pages/about.slint";
    assert!(
        read(&root, about).contains("title: \"Licenses\";"),
        "{about}: no Licenses entry under About"
    );
}

/// The Android app compiles the license text in (`pleochroma_text::LICENSE_TEXT`, shown on the
/// Licenses page) and references no file path, so there is no path to check; the text itself is
/// the repository file.
#[test]
fn android_licenses_page_uses_the_compiled_in_text() {
    let root = repo_root();
    let file = "apps/pleochroma-mobile-android/src/push/about.rs";
    let text = read(&root, file);
    assert!(
        text.contains("pleochroma_text::LICENSE_TEXT"),
        "{file}: the font license is not shown"
    );
    assert!(
        pleochroma_text::LICENSE_TEXT.contains("SIL OPEN FONT LICENSE"),
        "the compiled-in text is the Open Font License"
    );
}
