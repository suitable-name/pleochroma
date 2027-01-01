//! The HDR map of the render context and the file it came from.

use super::RenderContext;
use pleochroma::renderer::env_map::EnvironmentMap;
use std::sync::Arc;

impl RenderContext {
    /// Shows `map`, decoded from the file `source`: the map and its source change together.
    pub fn set_env_map(&mut self, map: Arc<EnvironmentMap>, source: &str) {
        self.env_map = Some(map);
        self.env_map_source = Some(Arc::from(source));
        self.env_map_pending = None;
        // The map's source bytes go with its last owner (`hdr_asset`).
    }

    /// Back to the studio rig: no map and no source.
    pub fn clear_env_map(&mut self) {
        self.env_map = None;
        self.env_map_source = None;
        self.env_map_pending = None;
    }

    /// Puts a remembered map and its source back (a lighting that ends restores the normal one).
    pub fn restore_env_map(&mut self, map: Option<Arc<EnvironmentMap>>, source: Option<Arc<str>>) {
        self.env_map = map;
        self.env_map_source = source;
    }

    /// The file of the map shown now, or `None` for the studio rig (and while the startup reload
    /// has not landed).
    #[must_use]
    pub fn shown_env_source(&self) -> Option<&str> {
        self.env_map.as_ref().and(self.env_map_source.as_deref())
    }

    /// The file of the map in use, what a saved lighting records: the map shown, or else the
    /// saved map the startup reload is still decoding. `None` for the studio rig.
    #[must_use]
    pub fn loaded_env_source(&self) -> Option<&str> {
        match self.env_map {
            Some(_) => self.env_map_source.as_deref(),
            None => self.env_map_pending.as_deref(),
        }
    }

    /// The startup reload of the saved map `source` is on its way.
    pub fn begin_saved_env_reload(&mut self, source: &str) {
        self.env_map_pending = Some(source.to_owned());
    }

    /// The startup reload failed: its map is not shown.
    pub fn end_saved_env_reload(&mut self) {
        self.env_map_pending = None;
    }

    /// Takes the wait for the saved map away, when the lighting it belongs to is put aside.
    #[must_use]
    pub const fn take_saved_env_reload(&mut self) -> Option<String> {
        self.env_map_pending.take()
    }
}

#[cfg(test)]
mod tests {
    use super::{super::snapshot_frame_inputs, *};
    use crate::bridge::remote::hdr_asset::{asset_for, load_hdr_file, tests::write_temp_hdr};
    use std::sync::Mutex;

    #[test]
    fn the_bytes_of_a_replaced_map_go_with_its_last_owner() {
        let path = write_temp_hdr("retired", 0.6);
        let (map, asset) = load_hdr_file(&path).unwrap();
        let bytes = Arc::downgrade(&asset.upload_bytes().unwrap());
        drop(asset);
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        RenderContext::lock(&ctx).set_env_map(map, "a");
        let frame = snapshot_frame_inputs(&ctx);
        RenderContext::lock(&ctx).clear_env_map();
        drop(snapshot_frame_inputs(&ctx));
        assert!(bytes.upgrade().is_some(), "the frame in work owns the map");
        std::thread::spawn(move || drop(frame)).join().unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(bytes.upgrade().is_none(), "nobody had to look");
    }

    #[test]
    fn a_map_that_comes_back_keeps_its_bytes() {
        let path = write_temp_hdr("back", 0.7);
        let (a, asset) = load_hdr_file(&path).unwrap();
        drop(asset);
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        RenderContext::lock(&ctx).set_env_map(Arc::clone(&a), "a");
        let first = snapshot_frame_inputs(&ctx).scene_generation;
        RenderContext::lock(&ctx).clear_env_map();
        drop(snapshot_frame_inputs(&ctx));
        RenderContext::lock(&ctx).restore_env_map(Some(Arc::clone(&a)), Some(Arc::from("a")));
        let restored = snapshot_frame_inputs(&ctx);
        let _ = std::fs::remove_file(&path);
        assert_ne!(restored.scene_generation, first);
        assert!(restored.env_map.is_some());
        assert!(asset_for(&a).is_some());
        assert_eq!(RenderContext::lock(&ctx).shown_env_source(), Some("a"));
    }
}
