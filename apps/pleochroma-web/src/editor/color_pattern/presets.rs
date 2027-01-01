//! The saved Color Pattern presets of the browser: the gallery's My Presets list, the preset
//! save (with the second-Save confirmation for a taken name) and delete. The port of the
//! desktop `apps/pleochroma-cut/src/gui/color_pattern/gallery_actions.rs` preset arms and the
//! presets half of `store.rs`, over `storage::pattern_presets` (`IndexedDB`, store
//! `pattern_presets`, keyed by the preset's stored name, holding the `encode_pattern` text).

use std::cell::RefCell;

use crate::{
    app::{
        Ctx,
        diagnostics::console_warn,
        push::{MessageKind, show_message},
    },
    storage::{LocalFuture, pattern_presets as store},
};
use pleochroma_cut_core::material::pattern::{
    ColorPattern, PatternCodecError, decode_pattern, encode_pattern,
};

use super::{push, stage, with_open};

pub(super) use pleochroma_editor::color_pattern::presets::PresetState;

/// The readable presets and the unreadable ones (with why), each by name.
pub(super) type PresetLists = (Vec<(String, ColorPattern)>, Vec<(String, PresetState)>);

thread_local! {
    /// The stored presets as last read or written.
    static CACHE: RefCell<PresetLists> = const { RefCell::new((Vec::new(), Vec::new())) };
}

/// The presets as last read or written.
pub(super) fn cached() -> PresetLists {
    CACHE.with(|cache| cache.borrow().clone())
}

/// What a stored preset text is to this build: readable, written by a newer build, or damaged.
fn state_of(text: &str) -> (Option<ColorPattern>, Option<PresetState>) {
    match decode_pattern(text) {
        Ok(pattern) => (Some(pattern), None),
        Err(PatternCodecError::UnsupportedVersion(_)) => (None, Some(PresetState::Newer)),
        Err(_) => (None, Some(PresetState::Damaged)),
    }
}

/// Splits the stored `(name, text)` rows into the readable presets and the unreadable ones.
fn classify(rows: &[(String, String)]) -> PresetLists {
    let mut saved = Vec::new();
    let mut unreadable = Vec::new();
    for (name, text) in rows {
        match state_of(text) {
            (Some(pattern), _) => saved.push((name.clone(), pattern)),
            (None, Some(state)) => unreadable.push((name.clone(), state)),
            (None, None) => {}
        }
    }
    (saved, unreadable)
}

/// Reads the stored presets and installs them in the cache (and the open dialog, if any).
fn reload(ctx: &Ctx) -> LocalFuture<'_, Result<(), String>> {
    Box::pin(async move {
        let rows = store::list().await?;
        let lists = classify(&rows);
        CACHE.with(|cache| *cache.borrow_mut() = lists.clone());
        let installed = with_open(|open| {
            open.saved_presets = lists.0;
            open.unreadable_presets = lists.1;
        })
        .is_some();
        if installed {
            push::present(ctx);
            stage::refresh(ctx);
        }
        Ok(())
    })
}

/// Reads the stored presets at start-up (in the background) and installs them when they arrive.
pub(super) fn load(ctx: &Ctx) {
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        if let Err(error) = reload(&ctx).await {
            console_warn(&format!("Color pattern presets are unavailable: {error}"));
        }
    });
}

/// Whether the `stored` rows of a name are still what the gallery listed under it (`seen`).
/// A preset this build cannot read is never replaced.
fn unchanged(seen: &[(String, ColorPattern)], stored: &[(String, String)]) -> Result<(), String> {
    let (readable, unreadable) = classify(stored);
    if let Some((name, _)) = unreadable.first() {
        return Err(format!(
            "The preset '{name}' was saved by a newer version or is damaged, so it is kept."
        ));
    }
    if readable != seen {
        return Err(
            "The saved presets changed in another tab, so nothing was written. Save again."
                .to_owned(),
        );
    }
    Ok(())
}

/// Writes `pattern` under `name`; the stored preset of that name, in any letter case, is
/// replaced in the same transaction.
pub(super) fn save(ctx: &Ctx, name: &str, pattern: &ColorPattern) {
    let name = name.trim();
    let text = match encode_pattern(pattern) {
        Ok(text) => text,
        Err(error) => {
            show_message(
                ctx,
                MessageKind::Error,
                &format!("The preset '{name}' could not be saved: {error}"),
            );
            return;
        }
    };
    let seen: Vec<(String, ColorPattern)> = CACHE.with(|cache| {
        cache
            .borrow()
            .0
            .iter()
            .filter(|(existing, _)| existing.eq_ignore_ascii_case(name))
            .cloned()
            .collect()
    });
    let ctx = ctx.clone();
    let name = name.to_owned();
    crate::platform::spawn_local(async move {
        let written = store::replace(name.clone(), text, move |stored| unchanged(&seen, stored));
        if let Err(error) = written.await {
            show_message(&ctx, MessageKind::Error, &error);
            // The gallery shows what the store holds, not what it held.
            if let Err(error) = reload(&ctx).await {
                console_warn(&format!("Color pattern presets are unavailable: {error}"));
            }
            return;
        }
        if let Err(error) = reload(&ctx).await {
            show_message(&ctx, MessageKind::Error, &error);
            return;
        }
        show_message(
            &ctx,
            MessageKind::Success,
            &format!("Saved the preset '{name}'."),
        );
    });
}

/// Deletes the stored preset `name` and reloads the gallery's lists.
pub(super) fn delete(ctx: &Ctx, name: &str) {
    let ctx = ctx.clone();
    let name = name.to_owned();
    crate::platform::spawn_local(async move {
        if let Err(error) = store::delete(name.clone()).await {
            show_message(&ctx, MessageKind::Error, &error);
            return;
        }
        let _ = with_open(|open| open.session.clear_delete_prompt());
        if let Err(error) = reload(&ctx).await {
            show_message(&ctx, MessageKind::Error, &error);
            return;
        }
        show_message(
            &ctx,
            MessageKind::Info,
            &format!("Deleted the preset '{name}'."),
        );
    });
}
