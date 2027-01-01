//! Text pin of the browser megakernel path (`async_impl.rs`), which only compiles for wasm32 and
//! so cannot be run on a host: the host test reads its source.

/// `async_impl.rs` without its comments (`//`, `///` and `//!` lines and tails).
fn code_without_comments() -> String {
    include_str!("async_impl.rs")
        .lines()
        .map(|line| line.find("//").map_or(line, |at| &line[..at]))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The browser megakernel path runs on the native path's persistent buffers: it keeps no
/// upload of its own (no scene, HDR, bind-group or staging allocation per call or chunk), takes
/// its scene buffers from `FrameSceneBuffers::ensure`, its slot resources from
/// `resolve_chunk_slot_resources`, its bind group from `build_chunk_bind_group` and copies into
/// the persistent staging slot, and settles the renderer after an error.
#[test]
fn the_browser_megakernel_path_allocates_nothing_per_chunk() {
    let code = code_without_comments();
    for forbidden in [
        "compute::upload(",
        "HdrEnvGpuData::upload",
        "HdrEnvGpuData::dummy",
        "build_bind_group(",
        "copy_to_staging_detached",
    ] {
        assert!(
            !code.contains(forbidden),
            "async_impl.rs must not use `{forbidden}`: it allocates per call or chunk"
        );
    }
    for required in [
        "FrameSceneBuffers::ensure(",
        "resolve_chunk_slot_resources(",
        "build_chunk_bind_group(",
        "copy_to_existing_staging",
        "self.scene_buffers = Some(",
        "settle_after_error(",
    ] {
        assert!(
            code.contains(required),
            "async_impl.rs must use `{required}`: the browser path shares the native buffers"
        );
    }
}

/// The text of the method that starts at `marker` in `code`, up to the next method.
fn body_of<'a>(code: &'a str, marker: &str) -> &'a str {
    let start = code.find(marker).expect("the function exists");
    let rest = &code[start + marker.len()..];
    let end = ["\n    fn ", "\n    async fn ", "\n}"]
        .iter()
        .filter_map(|next| rest.find(next))
        .min()
        .unwrap_or(rest.len());
    &rest[..end]
}

/// Whether the scene-buffer setup in `code` builds the buffers with the function that declines
/// an oversized map, and passes the decline on.
fn passes_the_decline_on(code: &str) -> bool {
    body_of(code, "fn ensure_scene_buffers_async(")
        .split_once("FrameSceneBuffers::ensure(")
        .is_some_and(|(_, call)| call.contains(")?;"))
}

/// The browser entry, which no native test can run, reaches the
/// environment decline its documentation states. Fails when the setup stops calling
/// `FrameSceneBuffers::ensure` or drops its error.
#[test]
fn the_browser_setup_reaches_the_environment_decline() {
    let code = code_without_comments();
    assert!(passes_the_decline_on(&code));
    let other_call = code.replace("FrameSceneBuffers::ensure(", "build_without_map(");
    assert_ne!(other_call, code);
    assert!(!passes_the_decline_on(&other_call));
}

/// The browser uses its shared preflight before reserving scratch.
#[test]
fn the_browser_frame_path_preflights_before_reserving_scratch() {
    let code = code_without_comments();
    let body = body_of(&code, "async fn accumulate_async");
    let validated = body
        .find("preflight_browser_frame(")
        .expect("browser preflight");
    let scratch = body.find("resize_sums(").expect("scratch reservation");
    assert!(validated < scratch);
    for hand_written in [
        "planes.is_empty()",
        "MAX_WORKGROUPS_PER_DIMENSION",
        "samples per pixel exceed",
        "accumulation buffer holds",
    ] {
        assert!(
            !code.contains(hand_written),
            "async_impl.rs keeps a hand-written check: `{hand_written}`"
        );
    }
}

/// The browser frame path keeps its scene buffers in the renderer across the await (a
/// dropped future loses nothing), and repairs the staging slots of a frame that never closed.
#[test]
fn the_browser_frame_path_keeps_its_scene_buffers_across_the_await() {
    let code = code_without_comments();
    let sum = body_of(&code, "async fn sum_frame_async");
    let frame = body_of(&code, "async fn frame_async");
    for body in [sum, frame] {
        assert!(
            !body.contains("scene_buffers.take()"),
            "an async body takes the scene buffers out of the renderer"
        );
    }
    assert!(sum.contains("self.async_frame.begin()"));
    assert!(sum.contains("self.staging.fill_with("));
    assert!(sum.contains("self.async_frame.close()"));
    assert!(frame.contains("ensure_scene_buffers_async("));
}

/// The module doc says what the browser path does with its buffers.
#[test]
fn the_frame_module_doc_describes_the_browser_path() {
    let doc = include_str!("mod.rs")
        .lines()
        .filter_map(|line| line.strip_prefix("//!"))
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        doc.contains(
            "path runs on the same persistent chunk buffers and \
             `bind_groups::build_chunk_bind_group`; it awaits the map instead of blocking, and \
             has no such overlap."
        ),
        "the module doc does not describe the browser path"
    );
    assert!(!doc.contains("keeps uploading through `bind_groups::build_bind_group`"));
}

/// The comment stripper cuts doc and tail comments, so a word in a comment cannot make
/// the pin above fail or pass.
#[test]
fn the_pin_ignores_words_in_comments() {
    let code = code_without_comments();
    assert!(!code.contains("Re-uploads every buffer"));
    assert!(include_str!("async_impl.rs").contains("compute::submit_detached"));
}
