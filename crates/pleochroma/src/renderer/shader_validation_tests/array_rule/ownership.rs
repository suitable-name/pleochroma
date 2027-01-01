//! Maps shader-file declarations to the actual compiled unit that owns them.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use super::{global::shader_files, scanned_units};
use crate::renderer::shader_validation_tests::module_cache::{
    DeclarationIndex, SymbolKind as Kind, declaration_index,
};

type Declaration<'a> = (Kind, &'a str);

/// The independent source-side name index. Partial WGSL files cannot be lowered
/// independently, so read top-level declarations while skipping nested comments and bodies.
fn declarations(source: &str) -> BTreeSet<Declaration<'_>> {
    let mut tokens = Tokens(source).peekable();
    let mut depth = 0;
    let mut entry = false;
    let mut names = BTreeSet::new();
    while let Some(token) = tokens.next() {
        match token {
            "{" => depth += 1,
            "}" => depth -= 1,
            "@" if depth == 0 => {
                entry |= matches!(tokens.peek(), Some(&("compute" | "vertex" | "fragment")));
            }
            _ if depth != 0 => {}
            _ => {
                let kind = match token {
                    "fn" if entry => Kind::Entry,
                    "fn" => Kind::Function,
                    "struct" => Kind::Struct,
                    "const" => Kind::Constant,
                    "override" => Kind::Override,
                    "alias" => Kind::Alias,
                    "var" => {
                        if tokens.peek() == Some(&"<") {
                            tokens
                                .by_ref()
                                .find(|&token| token == ">")
                                .expect("var address space");
                        }
                        Kind::Variable
                    }
                    _ => continue,
                };
                let name = tokens.next().expect("top-level declaration has a name");
                assert!(
                    names.insert((kind, name)),
                    "duplicate declaration {kind:?} {name}"
                );
                entry = false;
            }
        }
    }
    names
}

struct Tokens<'a>(&'a str);

impl<'a> Iterator for Tokens<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        loop {
            self.0 = self.0.trim_start();
            if let Some(after) = self.0.strip_prefix("//") {
                self.0 = after.find('\n').map_or("", |end| &after[end..]);
            } else if let Some(after) = self.0.strip_prefix("/*") {
                self.0 = after_comment(after);
            } else {
                break;
            }
        }
        let end = match self.0.as_bytes().first()? {
            first if first.is_ascii_alphanumeric() || *first == b'_' => self
                .0
                .bytes()
                .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                .count(),
            _ => self.0.chars().next()?.len_utf8(),
        };
        let (token, rest) = self.0.split_at(end);
        self.0 = rest;
        Some(token)
    }
}

fn after_comment(mut text: &str) -> &str {
    let mut depth = 1;
    while depth != 0 {
        let marker = text.find(['/', '*']).expect("unterminated WGSL comment");
        text = &text[marker..];
        if let Some(rest) = text.strip_prefix("/*") {
            depth += 1;
            text = rest;
        } else if let Some(rest) = text.strip_prefix("*/") {
            depth -= 1;
            text = rest;
        } else {
            text = &text[1..];
        }
    }
    text
}

/// File ownership is explicit. The common prefixes use one production consumer,
/// and each appended kernel points at the complete shader that owns its entry.
fn owner(file: &str) -> String {
    let (folder, leaf) = file.rsplit_once('/').unwrap_or(("", file));
    let unit = match file {
        "environment_sun.wgsl" | "environment_b.wgsl" => "environment.generated.wgsl",
        "event_wavefront/00_common.wgsl" => "ew_generate.generated.wgsl",
        "path_cache/branch_sig.wgsl" | "path_cache/complete.wgsl" => "path cache completion",
        "path_cache/phase_b.wgsl" => "path cache phase B",
        "transport_bounce/tray_shadow.wgsl" => "tray megakernel",
        "transport_functions/optics_tables_check.wgsl" | "transport_physics/optics_tables.wgsl" => {
            "optics_tables.wgsl + optics_tables_check.wgsl"
        }
        "transport_functions/crystal_boundary_probe.wgsl" => {
            "transport_functions + crystal_boundary_probe.wgsl"
        }
        "transport_functions/tray_shadow_check.wgsl" => "tray_shadow_check.wgsl",
        "transport_functions/tray_mirror_check.wgsl" => "tray_mirror_check.wgsl",
        "tool_probe.wgsl" => "spectral_transport + tool_probe.wgsl",
        "nee_probe.wgsl" => "spectral_transport + nee_probe.wgsl",
        "whitted/probe.wgsl" => "whitted + probe.wgsl",
        "sorted_queues.wgsl" => "sorted_prepare.generated.wgsl",
        "environment.wgsl"
        | "furnace.wgsl"
        | "layout_echo.wgsl"
        | "phase1_layout_echo.wgsl"
        | "phase2_layout_echo.wgsl"
        | "sorted_prepare.wgsl"
        | "sorted_wavefront.wgsl"
        | "spectral_transport.wgsl"
        | "spectral_transport_staged.wgsl"
        | "wavefront_transport.wgsl"
        | "zoning/zone_kernel_echo.wgsl"
        | "zoning/zone_table_echo.wgsl" => {
            return leaf.replace(".wgsl", ".generated.wgsl");
        }
        _ => match folder {
            "event_wavefront" => return leaf.replace(".wgsl", ".generated.wgsl"),
            "transport_physics" | "transport_bounce" | "zoning" => {
                "spectral_transport.generated.wgsl"
            }
            "transport_functions" => "transport_functions.generated.wgsl",
            "whitted" => "whitted.generated.wgsl",
            _ => leaf,
        },
    };
    unit.to_owned()
}

fn visible_declarations<'a>(unit: &'a str, index: &DeclarationIndex) -> BTreeSet<Declaration<'a>> {
    let ir: BTreeSet<Declaration<'_>> = index.declarations().collect();
    // Naga resolves aliases during lowering. Their names are checked in the source index.
    declarations(unit)
        .into_iter()
        .filter(|item| item.0 == Kind::Alias || ir.contains(item))
        .collect()
}

fn missing<'a>(file: &'a str, actual: &BTreeSet<Declaration<'_>>) -> Vec<Declaration<'a>> {
    let expected = declarations(file);
    assert!(!expected.is_empty(), "the shader file declares nothing");
    expected
        .into_iter()
        .filter(|item| !actual.contains(item))
        .collect()
}

const RUNTIME_ONLY: &[&str] = &[
    "path_cache/branch_sig.wgsl",
    "path_cache/complete.wgsl",
    "path_cache/phase_b.wgsl",
    "transport_bounce/tray_shadow.wgsl",
    "transport_functions/tray_mirror_check.wgsl",
    "transport_functions/tray_shadow_check.wgsl",
];

#[test]
fn every_wgsl_file_is_in_a_scanned_unit() {
    let prefix = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/shaders");
    let files = shader_files();
    assert!(files.len() > 20);
    let units = scanned_units();
    let mut errors = Vec::new();
    let mut by_owner = BTreeMap::new();
    for path in files {
        let file = path
            .strip_prefix(&prefix)
            .expect("shader file")
            .to_string_lossy()
            .replace('\\', "/");
        if !cfg!(feature = "gpu") && RUNTIME_ONLY.contains(&file.as_str()) {
            continue;
        }
        let owner = owner(&file);
        let unit = units
            .iter()
            .find(|(name, _)| *name == owner)
            .unwrap_or_else(|| panic!("{file}: compiled owner {owner} is missing"));
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let index = by_owner
            .entry(unit.0.as_str())
            .or_insert_with(|| visible_declarations(&unit.1, &declaration_index(&owner, &unit.1)));
        let missing = missing(&source, index);
        if !missing.is_empty() {
            errors.push(format!("{file} in {owner}: missing {missing:?}"));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[cfg(feature = "gpu")]
#[test]
fn the_run_time_only_files_are_exactly_those_the_run_time_units_alone_hold() {
    let units = scanned_units();
    let generated_or_standalone: Vec<_> = units
        .iter()
        .filter(|(name, _)| {
            name.as_bytes().ends_with(b".wgsl")
                && name != "tray_shadow_check.wgsl"
                && name != "tray_mirror_check.wgsl"
        })
        .map(|(_, source)| declarations(source))
        .collect();
    let prefix = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/shaders");
    for &file in RUNTIME_ONLY {
        let source = std::fs::read_to_string(prefix.join(file)).expect("runtime source file");
        let expected = declarations(&source);
        assert!(
            generated_or_standalone
                .iter()
                .all(|index| !expected.is_subset(index)),
            "{file} is also contained by a generated or standalone unit"
        );
        let label = owner(file);
        let unit = units
            .iter()
            .find(|(name, _)| *name == label)
            .unwrap_or_else(|| panic!("{file}: missing compiled owner {label}"));
        assert!(
            expected.is_subset(&declarations(&unit.1)),
            "{file}: incomplete runtime owner {label}"
        );
    }
}

#[test]
fn same_named_declarations_are_required_in_each_owning_unit() {
    let first = "const PI = 3u; @compute @workgroup_size(1) fn first() {}";
    let second = "const PI = 3u; @compute @workgroup_size(1) fn second() {}";
    for (name, source) in [("first.wgsl", first), ("second.wgsl", second)] {
        let commented = source.replace(
            "const PI",
            "/* outer /* nested */ */ const /* harmless */ PI",
        );
        let index = declaration_index(name, &commented);
        assert_eq!(
            missing(source, &visible_declarations(&commented, &index)),
            [] as [(Kind, &str); 0]
        );

        let removed = source.replace("const PI = 3u;", "// const PI = 3u;\n");
        let index = declaration_index(name, &removed);
        assert_eq!(
            missing(source, &visible_declarations(&removed, &index)),
            [(Kind::Constant, "PI")]
        );

        let wrong_unit = if name == "first.wgsl" { second } else { first };
        let index = declaration_index("wrong owner", wrong_unit);
        assert_eq!(
            missing(source, &visible_declarations(wrong_unit, &index)).len(),
            1
        );
    }
}
