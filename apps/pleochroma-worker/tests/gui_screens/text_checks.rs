//! Window checks of the texts the dialogs show, of the names and sentences they share, of the
//! keys that answer in them and of the Slint sources. They run in the `gui_screens` harness
//! (`cargo test -p pleochroma-worker --test gui_screens -- dialog_`).
//!
//! They assert properties, texts and callbacks through the window, and facts of the sources as
//! text; never pixels.

use super::{
    checks::press,
    dialogs::{
        FINGERPRINT, add_coordinator_code, add_coordinator_link, forget_dialog, pair_at, wizard_at,
    },
    gui_parts::{Check, expect, window},
    shell, shell_remote,
};
use pleochroma_worker::{
    control::backend::{AccessRole, Capabilities, CoordinatorState},
    gui::{
        app::{
            ActiveBackend, AddState, AppWindow, PairState, RunHereState, SettingsState, ShellState,
            SwitcherState,
        },
        pages::pair::{self, certificate_text},
        shell::badge,
        switcher::access_label,
    },
    test_support::gui::FakeBackend,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::{cell::Cell, net::IpAddr, path::Path, rc::Rc, sync::Arc};
use uiprobe::prelude::*;

/// Every check, in the order it runs.
pub const CHECKS: [Check; 10] = [
    (
        "dialog_pair_open_refuses_under_another_overlay",
        pair_open_refuses,
    ),
    ("dialog_pair_screen_uses_the_apps_texts", pair_screen_texts),
    (
        "dialog_add_and_shell_screens_use_the_apps_texts",
        add_and_shell_texts,
    ),
    ("dialog_return_in_pair_and_forget", return_keys),
    ("dialog_names_and_tray_wording_are_unified", unified_names),
    ("dialog_kit_font_and_veil_are_tokens", kit_tokens),
    ("dialog_state_properties_are_narrowed", narrowed_properties),
    ("dialog_shared_sentences_hold", shared_sentences),
    ("dialog_raw_inputs_clip_their_text", raw_inputs_clip),
    (
        "dialog_access_code_names_are_unified",
        access_code_names_are_unified,
    ),
];

/// The names the window no longer uses for the code of a monitor or an administrator: that
/// code is an "access code" (with the level "Monitor only" or "Full administration"), the link
/// it comes in is a "pairing link", and the code of a phone or a render computer is a "pairing
/// code".
const OLD_CODE_NAMES: [&str; 8] = [
    "admin code",
    "administrator code",
    "viewer code",
    "monitor code",
    "owner code",
    "connection code",
    "access key",
    "admin link",
];

/// The files with the extension `extension` below `folder` (a path below the worker's folder):
/// the path and the text, sorted.
fn files_below(folder: &str, extension: &str) -> Result<Vec<(String, String)>, Finding> {
    let mut pending = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join(folder)];
    let mut files = Vec::new();
    while let Some(dir) = pending.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| {
            Finding::simple("source", format!("cannot list {}: {e}", dir.display()))
        })?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == extension) {
                let text = std::fs::read_to_string(&path).map_err(|e| {
                    Finding::simple("source", format!("cannot read {}: {e}", path.display()))
                })?;
                files.push((path.display().to_string(), text));
            }
        }
    }
    files.sort();
    Ok(files)
}

/// The text between the quotes of `line`, piece by piece.
fn string_literals(line: &str) -> impl Iterator<Item = &str> {
    line.split('"').skip(1).step_by(2)
}

/// Every raw text input of the window sits in a rectangle that clips: a long text is cut at the
/// field, not drawn past it.
fn raw_inputs_clip() -> Result<(), Finding> {
    let mut inputs = 0_u32;
    for (path, text) in files_below("ui", "slint")? {
        for (at, _) in text.match_indices("TextInput {") {
            inputs += 1;
            let before = &text[..at];
            let clipped = before
                .rfind("Rectangle {")
                .is_some_and(|start| before[start..].contains("clip: true;"));
            expect(
                clipped,
                &format!("a raw TextInput in {path} is not inside a rectangle that clips"),
            )?;
        }
    }
    expect(inputs > 0, "the scan found no raw TextInput at all")
}

/// No text of the window (a string of a `.slint` file or of the Rust code of the window, no
/// comment) uses an old name for the access code, and the reason a monitor is given for a
/// refused action uses the new ones.
fn access_code_names_are_unified() -> Result<(), Finding> {
    let reason = Capabilities::monitor().denied_reason().to_lowercase();
    expect(
        reason.contains("full administration")
            && !OLD_CODE_NAMES.iter().any(|name| reason.contains(name)),
        "the reason shown to a monitor does not name Full administration",
    )?;
    let mut files = files_below("ui", "slint")?;
    files.extend(files_below("src/gui", "rs")?);
    for (path, text) in &files {
        for line in text.lines().filter(|l| !l.trim_start().starts_with("//")) {
            for literal in string_literals(line) {
                let lower = literal.to_lowercase();
                if let Some(old) = OLD_CODE_NAMES.iter().find(|name| lower.contains(*name)) {
                    return Err(Finding::simple(
                        "names",
                        format!("{path} says \"{old}\" in a text: {literal}"),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The text of the source file `relative` (a path below the worker's folder).
fn source(relative: &str) -> Result<String, Finding> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    std::fs::read_to_string(&path)
        .map_err(|e| Finding::simple("source", format!("cannot read {}: {e}", path.display())))
}

/// A counter and the callback body that bumps it.
fn counter() -> (Rc<Cell<u32>>, impl Fn() + 'static) {
    let hits = Rc::new(Cell::new(0_u32));
    let bump = Rc::clone(&hits);
    (hits, move || bump.set(bump.get() + 1))
}

/// Wires the real pairing dialog of `window` to a running fake coordinator.
fn wire_pair(window: &AppWindow) {
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    pair::wire(window, &ActiveBackend::new(backend));
}

/// An overlay that covers the window, by name, and how a check opens it.
type Cover = (&'static str, fn(&AppWindow));

/// The pairing dialog opened through its real open path (the callback the tray and the top bar
/// call) refuses while the wizard, "Add a coordinator" or the forget confirmation is open, and
/// opens in a window with no overlay.
fn pair_open_refuses() -> Result<(), Finding> {
    let free = window(0)?;
    wire_pair(&free);
    free.global::<PairState>().invoke_open_requested(0);
    pump(200);
    expect(
        free.global::<PairState>().get_open(),
        "the pairing dialog does not open in a window with no overlay",
    )?;
    let covers: [Cover; 4] = [
        ("Run a coordinator here", |w| {
            w.global::<RunHereState>().set_open(true);
        }),
        ("Add a coordinator", add_coordinator_link),
        ("the first-run wizard", |w| wizard_at(w, 0, 0)),
        ("the forget confirmation", forget_dialog),
    ];
    for (name, cover) in covers {
        let window = window(0)?;
        wire_pair(&window);
        cover(&window);
        pump(200);
        window.global::<PairState>().invoke_open_requested(0);
        pump(200);
        expect(
            !window.global::<PairState>().get_open(),
            &format!("the pairing dialog opened under {name}"),
        )?;
    }
    Ok(())
}

/// The pairing screens show the certificate text, the access level, the address chips and the
/// code picture the way the app makes them.
fn pair_screen_texts() -> Result<(), Finding> {
    let paired = window(0)?;
    pair_at(&paired, 0, 2);
    pump(200);
    let state = paired.global::<PairState>();
    let certificate = state.get_device_certificate();
    expect(
        certificate.as_str() == certificate_text(FINGERPRINT),
        "the paired screen's certificate is not the app's certificate text",
    )?;
    expect(
        certificate.contains('\u{2026}') && certificate.len() < FINGERPRINT.len(),
        "the paired screen shows the whole fingerprint",
    )?;
    expect(
        state.get_device_access().as_str() == "Viewer",
        "the paired screen does not name the access level of a phone",
    )?;
    let computer = window(0)?;
    pair_at(&computer, 1, 1);
    pump(200);
    let chips: Vec<String> = computer
        .global::<PairState>()
        .get_addresses()
        .iter()
        .map(|chip| chip.to_string())
        .collect();
    expect(!chips.is_empty(), "the computer tab shows no address chip")?;
    for chip in &chips {
        let (address, adapter) = chip.split_once(" \u{b7} ").unwrap_or((chip.as_str(), ""));
        expect(
            address.parse::<IpAddr>().is_ok() && !adapter.is_empty(),
            &format!("the chip {chip} is not an address without a port, a dot and an adapter"),
        )?;
    }
    let waiting = window(0)?;
    pair_at(&waiting, 0, 1);
    expect(
        waiting.global::<PairState>().get_qr().size().width > 0,
        "a code that waits for its phone shows no picture",
    )?;
    for phase in [0, 3, 4, 5] {
        let stopped = window(0)?;
        pair_at(&stopped, 0, phase);
        expect(
            stopped.global::<PairState>().get_qr().size().width == 0,
            &format!("phase {phase} still shows the picture of a code"),
        )?;
    }
    let expired = window(0)?;
    pair_at(&expired, 1, 3);
    expect(
        expired.global::<PairState>().get_link_shown().is_empty(),
        "an expired code still shows its link",
    )
}

/// "Add a coordinator", the sidebar badges and the place of a remote coordinator show the app's
/// own texts.
fn add_and_shell_texts() -> Result<(), Finding> {
    let linked = window(0)?;
    add_coordinator_link(&linked);
    pump(200);
    let add = linked.global::<AddState>();
    expect(
        add.get_link_access().as_str() == access_label(AccessRole::Admin),
        "the Add screen does not name the access level the way the app does",
    )?;
    expect(
        add.get_link_place().as_str() == "192.168.178.41:7878",
        "the Add screen does not show the address of the link",
    )?;
    let typed = window(0)?;
    add_coordinator_code(&typed);
    pump(200);
    let add = typed.global::<AddState>();
    expect(
        add.get_mode() == 1
            && !add.get_can_connect()
            && add.get_status_level() == 1
            && !add.get_status_text().is_empty(),
        "the code tab does not show the app's hint for a missing code",
    )?;
    let local = window(0)?;
    shell(&local, 0);
    let state = local.global::<ShellState>();
    expect(
        state.get_devices_badge().as_str() == badge(2)
            && state.get_jobs_badge().as_str() == badge(3),
        "the sidebar counters are not the app's badges",
    )?;
    let remote = window(0)?;
    shell_remote(&remote, 0);
    let place = remote.global::<ShellState>().get_coordinator_place();
    expect(
        place
            .strip_prefix("Remote \u{b7} ")
            .is_some_and(|host| host.parse::<IpAddr>().is_ok()),
        "the place of a remote coordinator is not \"Remote \u{b7} <host>\"",
    )
}

/// Return does what the default button of the dialog does: the paired dialog closes, a stale or
/// failed code asks for a new one, and the forget confirmation cancels and forgets nothing.
fn return_keys() -> Result<(), Finding> {
    let paired = window(0)?;
    pair_at(&paired, 0, 2);
    let (closed, bump) = counter();
    paired.global::<PairState>().on_close_requested(bump);
    pump(300);
    press(&paired, Key::Return);
    pump(200);
    expect(closed.get() == 1, "Return did not close the paired dialog")?;
    for phase in [3, 5] {
        let stale = window(0)?;
        pair_at(&stale, 0, phase);
        let (asked, bump) = counter();
        stale.global::<PairState>().on_new_code(bump);
        pump(300);
        press(&stale, Key::Return);
        pump(200);
        expect(
            asked.get() == 1,
            &format!("Return did not ask for a new code in phase {phase}"),
        )?;
    }
    let forget = window(0)?;
    forget_dialog(&forget);
    let (forgotten, bump) = counter();
    forget.global::<SwitcherState>().on_forget_confirmed(bump);
    pump(300);
    press(&forget, Key::Return);
    pump(200);
    expect(
        !forget.global::<SwitcherState>().get_forget_open(),
        "Return on the opened confirmation did not close it",
    )?;
    expect(
        forgotten.get() == 0,
        "Return on the opened confirmation forgot the coordinator",
    )
}

/// The names of the access levels and codes and the wording about the tray are the same
/// everywhere they appear.
fn unified_names() -> Result<(), Finding> {
    expect(
        access_label(AccessRole::Admin) == "Full administration"
            && access_label(AccessRole::Monitor) == "Monitor only",
        "the access levels have other names than Full administration and Monitor only",
    )?;
    for (file, needles) in [
        (
            "ui/pages/settings_sections.slint",
            &[
                "Create an access code",
                "labels: [\"Monitor only\", \"Full administration\"]",
                "Closing the window keeps the coordinator running (in the tray, or minimized where there is no tray)",
            ][..],
        ),
        (
            "ui/add_coordinator.slint",
            &[
                "accessible-label: \"Access code\"",
                "accessible-label: \"Pairing link\"",
            ][..],
        ),
        (
            "ui/pages/render_add_dialog.slint",
            &["Paste the pairing link"][..],
        ),
        (
            "ui/pair_dialog.slint",
            &["Choose File > Remote Rendering... and paste the link under Connect with a Pairing Link"][..],
        ),
        (
            "src/gui/pages/settings.rs",
            &[
                "Start with Windows (in the tray)",
                "Start at login (in the tray where there is one)",
            ][..],
        ),
    ] {
        let text = source(file)?;
        for needle in needles {
            expect(
                text.contains(needle),
                &format!("{file} does not say {needle}"),
            )?;
        }
    }
    let window = window(0)?;
    expect(
        window
            .global::<SettingsState>()
            .get_autostart_label()
            .as_str()
            == "Start at login (in the tray where there is one)",
        "the autostart option promises a tray that may not be there",
    )
}

/// The monospace family does not name one system's font only, and the white veil over a dead
/// code picture is a theme token, not a color mixed by hand.
fn kit_tokens() -> Result<(), Finding> {
    let theme = source("../../crates/pleochroma-ui-kit/ui/theme.slint")?;
    let mono = theme
        .lines()
        .find(|line| line.contains("property <string> font-mono:"))
        .ok_or_else(|| Finding::simple("source", "the theme has no font-mono".to_owned()))?;
    expect(
        mono.contains("Platform.os") && mono.contains("\"monospace\""),
        "font-mono does not fall back to the generic monospace family off Windows and macOS",
    )?;
    expect(
        theme.contains("out property <color> qr-veil:"),
        "the theme has no qr-veil token",
    )?;
    let pair = source("ui/pair_dialog.slint")?;
    expect(
        pair.contains("Theme.qr-veil") && pair.contains("Theme.text-on-accent"),
        "the pairing dialog does not use the veil and ink tokens",
    )?;
    for (path, tokens) in [
        (
            "ui/pair_dialog.slint",
            &["Theme.qr-veil", "Theme.surface-warning"][..],
        ),
        (
            "ui/frame.slint",
            &[
                "Theme.danger-surface",
                "Theme.surface-warning",
                "Theme.surface-info",
            ],
        ),
        ("ui/wizard.slint", &["Theme.accent-cyan-surface"][..]),
    ] {
        let text = source(path)?;
        expect(
            !text.contains("with-alpha("),
            &format!("{path} mixes a surface by hand"),
        )?;
        for token in tokens {
            expect(
                text.contains(token),
                &format!("{path} does not use {token}"),
            )?;
        }
    }
    expect(
        pair.matches("color: Theme.text-on-accent;").count() >= 2
            && !pair.contains("Theme.bg-darkest"),
        "the code and its expiry message both need the ink token",
    )?;
    expect(
        source("ui/pages/devices.slint")?.contains("Theme.danger-surface"),
        "the Devices warning does not use the danger surface token",
    )?;
    // The veil is the token everywhere: no file mixes the white at that opacity by hand.
    for (path, text) in files_below("ui", "slint")? {
        expect(
            !text.contains("with-alpha(0.93)"),
            &format!("{path} mixes the veil's white by hand"),
        )?;
    }
    expect(
        source("ui/pages/render_add_dialog.slint")?.contains("Theme.qr-veil"),
        "the render computer dialog does not use the veil token",
    )
}

/// The properties only Rust writes are declared `in`, and the removed problem action is gone.
fn narrowed_properties() -> Result<(), Finding> {
    for (file, declaration) in [
        ("ui/pair_dialog.slint", "<bool> open"),
        ("ui/pair_dialog.slint", "<int> mode"),
        ("ui/pair_dialog.slint", "<int> phase"),
        ("ui/add_coordinator.slint", "<bool> open"),
        ("ui/shell_state.slint", "<bool> can-pair"),
    ] {
        let text = source(file)?;
        expect(
            text.contains(&format!("in property {declaration}:")),
            &format!("{file} does not declare {declaration} as `in`"),
        )?;
        expect(
            !text.contains(&format!("in-out property {declaration}:")),
            &format!("{file} declares {declaration} as `in-out` again"),
        )?;
    }
    Ok(())
}

/// The sentences the comments and the wizard state about the code are true.
fn shared_sentences() -> Result<(), Finding> {
    let wizard = source("ui/wizard.slint")?;
    let sentence = "Runs only while you are logged in. The window starts minimized, in the tray where there is one.";
    expect(
        wizard.matches(sentence).count() == 2,
        "the wizard's two login options do not both say where the window starts",
    )?;
    let pages = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/pages");
    let entries = std::fs::read_dir(&pages)
        .map_err(|e| Finding::simple("source", format!("cannot list {}: {e}", pages.display())))?;
    for entry in entries.flatten() {
        let file = entry.path();
        if file.extension().is_some_and(|ext| ext == "slint") {
            let text = std::fs::read_to_string(&file).map_err(|e| {
                Finding::simple("source", format!("cannot read {}: {e}", file.display()))
            })?;
            expect(
                !text.contains("@pleochroma-kit"),
                &format!(
                    "{} imports the kit itself, but frame.slint says pages import it from there",
                    file.display()
                ),
            )?;
        }
    }
    Ok(())
}
