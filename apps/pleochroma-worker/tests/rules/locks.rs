//! The lock-helper rule of the window: one way to lock a mutex that a panic may have poisoned.
//!
//! `src/gui/util.rs` holds `lock`, the one helper that locks a mutex and takes the data of a
//! poisoned one. No other file below `src/gui/` defines a function that returns a `MutexGuard`
//! (a second copy of the same helper under another name, such as `locked`, is exactly that).
//!
//! The helper itself is `blocks::lock::lock`, which `gui::util` re-exports. A second rule
//! (`LOCK_COPY`) holds the whole crate to it: no file but `src/blocks/lock.rs` defines a function
//! that takes a `&Mutex<T>` and returns a `MutexGuard<..>` (a local copy of the helper, whatever
//! its name). A method that guards one field of its own type is not a copy.
//! There is no allow list for these rules: they must end clean.

use pleochroma_rules::{Breach, code_view};

use super::{Sample, assert_samples, breach};

/// The rule name of the form above.
pub const LOCK_HELPER: &str = "LOCK_HELPER";

/// The rule name of a local copy of the generic lock helper.
pub const LOCK_COPY: &str = "LOCK_COPY";

/// Poison recovery belongs in the shared helpers for both production and test code.
pub const INLINE_POISON: &str = "INLINE_POISON";

/// The one file of the window that may define a function returning a `MutexGuard`.
const LOCK_FILE: &str = "src/gui/util.rs";

/// The one file of the crate that defines the generic lock helper.
const HELPER_FILE: &str = "src/blocks/lock.rs";

/// Whether the path names a Rust source file.
fn is_rust_file(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
}

/// Match a generic type by the final segment of its path. Stop at the first type argument
/// so a wrapper such as `Arc<Mutex<T>>` does not count as a mutex.
fn generic_type(ty: &str, name: &str) -> bool {
    let Some((path, _)) = ty.split_once('<') else {
        return false;
    };
    path.chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == ':' || c.is_whitespace())
        && path
            .rsplit("::")
            .next()
            .is_some_and(|last| last.trim() == name)
}

fn copies_lock(signature: &str) -> bool {
    let Some((args, result)) = signature.rsplit_once("->") else {
        return false;
    };
    generic_type(result, "MutexGuard")
        && args.split('&').skip(1).any(|arg| {
            let ty = arg.trim_start();
            let ty = ty.strip_prefix('\'').map_or(ty, |lifetime| {
                lifetime.trim_start_matches(|c: char| c.is_alphanumeric() || c == '_')
            });
            generic_type(ty, "Mutex")
        })
}

/// Check each signature, including multiline declarations, and report the line of `fn`.
pub fn lock_copy_breaches(path: &str, text: &str) -> Vec<Breach> {
    if !is_rust_file(path) || path == HELPER_FILE || !text.contains("MutexGuard") {
        return Vec::new();
    }
    let code = code_view(path, text);
    let mut found = Vec::new();
    for (offset, _) in code.match_indices("fn") {
        let tail = &code[offset + 2..];
        if !tail.starts_with(char::is_whitespace)
            || code[..offset].ends_with(|c: char| c.is_alphanumeric() || c == '_')
        {
            continue;
        }
        let signature = tail.split(['{', '}', ';']).next().unwrap_or_default();
        if copies_lock(signature) {
            let index = code[..offset].matches('\n').count();
            found.push(breach(
                path,
                index + 1,
                LOCK_COPY,
                text.lines().nth(index).unwrap_or_default(),
            ));
        }
    }
    found
}

/// The breaches of the lock-helper rule in one file: every code line of a file below
/// `src/gui/` (other than the helper's own) whose function returns a `MutexGuard`.
pub fn lock_helper_breaches(path: &str, text: &str) -> Vec<Breach> {
    let in_window = path.starts_with("src/gui/") && is_rust_file(path);
    if !in_window || path == LOCK_FILE {
        return Vec::new();
    }
    let code = code_view(path, text);
    let raw: Vec<&str> = text.lines().collect();
    code.lines()
        .enumerate()
        .filter(|(_, line)| line.contains("-> MutexGuard<"))
        .map(|(index, _)| breach(path, index + 1, LOCK_HELPER, raw.get(index).unwrap_or(&"")))
        .collect()
}

/// Check the path even when a line break or a comment separates its parts.
pub fn inline_poison_breaches(path: &str, text: &str) -> Vec<Breach> {
    if !is_rust_file(path) || path == HELPER_FILE || !text.contains("PoisonError") {
        return Vec::new();
    }
    let code = code_view(path, text);
    let mut found = Vec::new();
    for (offset, name) in code.match_indices("PoisonError") {
        let ident = |c: char| c == '_' || c.is_alphanumeric();
        if code[..offset].ends_with(ident) {
            continue;
        }
        let Some(rest) = code[offset + name.len()..]
            .trim_start()
            .strip_prefix("::")
            .and_then(|tail| tail.trim_start().strip_prefix("into_inner"))
        else {
            continue;
        };
        if !rest.starts_with(ident) {
            let index = code[..offset].matches('\n').count();
            found.push(breach(
                path,
                index + 1,
                INLINE_POISON,
                text.lines().nth(index).unwrap_or_default(),
            ));
        }
    }
    found
}

#[test]
fn inline_poison_rule_reports_its_samples() {
    let mutex = "m.lock().unwrap_or_else(PoisonError::into_inner)";
    let positives: &[Sample<'_>] = &[
        ("src/jobs.rs", mutex),
        (
            "tests/window.rs",
            "r.read().unwrap_or_else(std::sync::PoisonError::into_inner)",
        ),
        (
            "src/serve.rs",
            "cv.wait(g).unwrap_or_else(PoisonError::into_inner)",
        ),
        (
            "src/serve.rs",
            "r.write().unwrap_or_else(PoisonError\n    :: into_inner)",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (HELPER_FILE, mutex),
        ("src/jobs.rs", "crate::blocks::lock::lock(&m)"),
        ("src/jobs.rs", "// PoisonError::into_inner"),
        (
            "tests/rules/locks.rs",
            r#"let sample = "PoisonError::into_inner";"#,
        ),
    ];
    assert_samples(
        "inline poison rule",
        inline_poison_breaches,
        positives,
        negatives,
    );
}

#[test]
fn lock_helper_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        (
            "src/gui/remote.rs",
            "fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {\n    m.lock().unwrap_or_else(PoisonError::into_inner)\n}",
        ),
        (
            "src/gui/switcher.rs",
            "fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {\n    mutex.lock().unwrap_or_else(PoisonError::into_inner)\n}",
        ),
        (
            "src/gui/pages/log.rs",
            "impl Cell {\n    fn guard(&self) -> MutexGuard<'_, State> {\n        self.0.lock().unwrap()\n    }\n}",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "src/gui/util.rs",
            "pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {\n    mutex.lock().unwrap_or_else(PoisonError::into_inner)\n}",
        ),
        (
            "src/gui/remote.rs",
            "use crate::gui::util::lock;\nfn f() { let _g = lock(&m); }",
        ),
        ("src/gui/remote.rs", "// fn lock() -> MutexGuard<'_, T> {}"),
        (
            "src/gui/remote.rs",
            "/// `fn locked() -> MutexGuard<'_, T>`\nfn f() {}",
        ),
        (
            "src/settings/store.rs",
            "fn lock() -> MutexGuard<'static, Option<Store>> {\n}",
        ),
        ("src/gui/app.ui", "fn lock() -> MutexGuard<'_, T> {}"),
    ];
    assert_samples(
        "lock helper rule",
        lock_helper_breaches,
        positives,
        negatives,
    );
}

#[test]
fn lock_copy_rule_reports_its_samples() {
    let copy = "fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {\n    mutex.lock().unwrap_or_else(PoisonError::into_inner)\n}";
    let positives: &[Sample<'_>] = &[
        ("src/join/handle.rs", copy),
        (
            "src/serve/live_render.rs",
            "pub(crate) fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {\n}",
        ),
        (
            "src/coordinator/job/own_slot.rs",
            "fn guard<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {\n}",
        ),
        ("tests/gui_screens/gui_pages/mod.rs", copy),
        (
            "src/job.rs",
            "fn guard<'a, T>(\n    m: &'a ::std::sync::Mutex<T>,\n) -> std::sync::MutexGuard<'a, T> {\n}",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        ("src/blocks/lock.rs", copy),
        (
            "src/test_support/gui.rs",
            "fn lock(&self) -> MutexGuard<'_, Inner> {\n    lock(&self.inner)\n}",
        ),
        (
            "src/join/handle.rs",
            "use crate::blocks::lock::lock;\nfn f() { let _g = lock(&m); }",
        ),
        (
            "src/join/handle.rs",
            "// fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {}",
        ),
        ("src/join/handle.rs", "fn f(m: &Mutex<u8>) -> u8 { 1 }"),
        (
            "src/job.rs",
            "fn guard(m: &OtherMutex<T>) -> MutexGuard<'_, T> {}",
        ),
        (
            "src/job.rs",
            "fn lock(&self) -> std::sync::MutexGuard<'_, T> {}",
        ),
        (
            "src/job.rs",
            "fn f(m: &Mutex<T>) {} fn g(&self) -> MutexGuard<'_, T> {}",
        ),
    ];
    assert_samples("lock copy rule", lock_copy_breaches, positives, negatives);
}

#[test]
fn lock_helper_rule_names_the_line_of_the_signature() {
    let found = lock_helper_breaches(
        "src/gui/remote.rs",
        "fn a() {}\n\nfn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {\n    todo!()\n}\n",
    );
    assert_eq!(found.iter().map(|b| b.line).collect::<Vec<_>>(), [3]);
    assert!(found.iter().all(|b| b.rule == LOCK_HELPER));
}
