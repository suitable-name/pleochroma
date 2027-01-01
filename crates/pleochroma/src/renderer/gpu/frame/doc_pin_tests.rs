//! Statements of the frame documentation about warnings, material eligibility and
//! environment declines, each tied to the item it documents. The behaviour they state is tested
//! beside the code (`tables_buffer`, `accumulate`, `gpu_hardware_tests`).

/// The sources the pins read, in the order of [`Pin::file`].
const SOURCES: [&str; 5] = [
    include_str!("mod.rs"),
    include_str!("accumulate.rs"),
    include_str!("async_impl.rs"),
    include_str!("accumulate/turn_setup.rs"),
    include_str!("tables_buffer.rs"),
];

const MOD: usize = 0;
const ACCUMULATE: usize = 1;
const ASYNC: usize = 2;
const TURN_SETUP: usize = 3;
const TABLES: usize = 4;

/// Which documentation block a pin reads.
#[derive(Clone, Copy)]
enum Block {
    /// The `///` block above the line that starts with this declaration.
    Item(&'static str),
    /// The bullet of the module documentation that starts with this heading.
    Bullet(&'static str),
}

struct Pin {
    name: &'static str,
    file: usize,
    block: Block,
    required: &'static [&'static str],
    forbidden: &'static [&'static str],
}

const PINS: [Pin; 9] = [
    Pin {
        name: "warning scope",
        file: TABLES,
        block: Block::Item("pub(super) fn effective_class("),
        required: &["one warning per process"],
        forbidden: &["per renderer"],
    },
    Pin {
        name: "material routing",
        file: MOD,
        block: Block::Bullet("**Material routing.**"),
        required: &["[`GpuFrameError::SceneDeclined`]"],
        forbidden: &["with [`GpuFrameError::UnsupportedMaterial`]"],
    },
    Pin {
        name: "UnsupportedMaterial",
        file: MOD,
        block: Block::Item("UnsupportedMaterial(String),"),
        required: &["cached (path reuse) pass", "[`Self::SceneDeclined`]"],
        forbidden: &["unreachable"],
    },
    Pin {
        name: "HDR maps",
        file: MOD,
        block: Block::Bullet("**HDR environment maps.**"),
        required: &["[`GpuFrameError::UnsupportedEnvironment`] is reachable"],
        forbidden: &["unreachable"],
    },
    Pin {
        name: "UnsupportedEnvironment",
        file: MOD,
        block: Block::Item("UnsupportedEnvironment,"),
        required: &["`max_storage_buffer_binding_size`"],
        forbidden: &["unreachable"],
    },
    Pin {
        name: "accumulate",
        file: ACCUMULATE,
        block: Block::Item("pub fn accumulate("),
        required: &[
            "[`GpuFrameError::SceneDeclined`]",
            "[`GpuFrameError::UnsupportedEnvironment`] if",
        ],
        forbidden: &["unreachable"],
    },
    Pin {
        name: "accumulate_async",
        file: ASYNC,
        block: Block::Item("pub async fn accumulate_async("),
        required: &[
            "[`GpuFrameError::SceneDeclined`]",
            "[`GpuFrameError::UnsupportedEnvironment`] for an HDR map",
        ],
        forbidden: &["unreachable", "UnsupportedMaterial"],
    },
    Pin {
        name: "browser scene buffers",
        file: ASYNC,
        block: Block::Item("fn ensure_scene_buffers_async("),
        required: &["An oversized HDR map declines"],
        forbidden: &["unreachable"],
    },
    Pin {
        name: "prepare_turn",
        file: TURN_SETUP,
        block: Block::Item("pub(in super::super) fn prepare_turn<'a>("),
        required: &[
            "[`GpuFrameError::SceneDeclined`]",
            "[`GpuFrameError::UnsupportedEnvironment`]",
        ],
        forbidden: &["unreachable", "accumulate_turn_body"],
    },
];

/// The text of `block` in `source`, its lines joined by single spaces.
fn block_text(source: &str, block: Block) -> String {
    let lines: Vec<&str> = source.lines().map(str::trim_start).collect();
    let mut doc: Vec<&str> = Vec::new();
    match block {
        Block::Item(declaration) => {
            let at = lines
                .iter()
                .position(|line| line.starts_with(declaration))
                .unwrap_or_else(|| panic!("no declaration `{declaration}`"));
            doc.extend(
                lines[..at]
                    .iter()
                    .rev()
                    .take_while(|line| line.starts_with("///") || line.starts_with("#["))
                    .filter_map(|line| line.strip_prefix("///")),
            );
            doc.reverse();
        }
        Block::Bullet(heading) => {
            let module: Vec<&str> = lines
                .iter()
                .filter_map(|line| line.strip_prefix("//!"))
                .map(str::trim)
                .collect();
            let start = module
                .iter()
                .position(|line| line.contains(heading))
                .unwrap_or_else(|| panic!("no bullet `{heading}`"));
            doc.push(module[start]);
            doc.extend(
                module[start + 1..]
                    .iter()
                    .take_while(|line| !line.starts_with("- **") && !line.starts_with('#')),
            );
        }
    }
    doc.join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The names of the pins `sources` break.
fn violations(sources: &[&str; 5]) -> Vec<&'static str> {
    PINS.iter()
        .filter(|pin| {
            let text = block_text(sources[pin.file], pin.block);
            !pin.required.iter().all(|phrase| text.contains(phrase))
                || pin.forbidden.iter().any(|phrase| text.contains(phrase))
        })
        .map(|pin| pin.name)
        .collect()
}

/// The violations after `change` rewrote the source `file`.
fn violations_after(file: usize, change: impl Fn(&str) -> String) -> Vec<&'static str> {
    let changed = change(SOURCES[file]);
    assert_ne!(changed, SOURCES[file], "the control changes the source");
    let mut sources = SOURCES;
    sources[file] = &changed;
    violations(&sources)
}

/// Every pinned statement stands at its own item. Fails when one is
/// reworded, moved away from its item, or claims the opposite.
#[test]
fn each_frame_statement_stands_at_its_own_item() {
    assert_eq!(violations(&SOURCES), [] as [&str; 0]);

    let per_renderer = violations_after(TABLES, |source| {
        source.replacen("one warning per process", "one warning per renderer", 1)
    });
    assert_eq!(per_renderer, ["warning scope"]);

    let moved = violations_after(TABLES, |source| {
        let without = source.replacen("one warning per process", "a warning", 1);
        format!("{without}\n/// one warning per process\n")
    });
    assert_eq!(moved, ["warning scope"]);

    let sync_only = violations_after(ACCUMULATE, |source| {
        source.replacen(
            "[`GpuFrameError::UnsupportedEnvironment`] if",
            "[`GpuFrameError::UnsupportedEnvironment`] is unreachable, even if",
            1,
        )
    });
    assert_eq!(sync_only, ["accumulate"]);

    let async_only = violations_after(ASYNC, |source| {
        source.replacen(
            "for an HDR map above one storage binding",
            "for an HDR map, which is unreachable",
            1,
        )
    });
    assert_eq!(async_only, ["accumulate_async"]);
}
