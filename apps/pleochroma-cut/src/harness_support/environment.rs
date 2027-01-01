//! What the live view of the newest window traces as its surroundings (`ui-harness` only).

use super::REGISTERED;
use crate::bridge::{remote::hdr_asset::asset_for, render_thread::RenderContext};
use std::sync::{Arc, Weak};

/// The HDR environment of the live view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveEnvironment {
    /// Whether a map is traced; `false` is the studio rig.
    pub has_map: bool,
    /// The file the traced map came from.
    pub source: Option<String>,
    /// The exact bytes the traced map was decoded from; `None` without a map that came from a
    /// file, or when the file cannot be read again.
    pub bytes: Option<Arc<Vec<u8>>>,
}

/// The environment of the window built last; `None` without one. UI thread only.
#[must_use]
pub fn active_environment() -> Option<ActiveEnvironment> {
    let render_ctx = REGISTERED.with(|cell| {
        cell.borrow()
            .as_ref()
            .and_then(|registered| registered.render_ctx.as_ref())
            .and_then(Weak::upgrade)
    })?;
    let ctx = RenderContext::lock(&render_ctx);
    let map = ctx.env_map.clone();
    let source = ctx.env_map_source.as_deref().map(str::to_owned);
    drop(ctx);
    let bytes = map
        .as_ref()
        .and_then(asset_for)
        .and_then(|asset| asset.upload_bytes().ok());
    Some(ActiveEnvironment {
        has_map: map.is_some(),
        source,
        bytes,
    })
}
