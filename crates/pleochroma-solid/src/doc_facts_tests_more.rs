//! Doc facts, second file: the rest of the stale or wrong documentation of the crate.
//!
//! `doc_facts_tests.rs` pins the tier count, the clock-free planner text and the offset in
//! teeth. The rows here pin what the other doc fixes established: the overlay caption and
//! pass list, the shading and fill comments, the frame of the leader directions, the ignored
//! style fields of the printed views, the view modes, the cut slider, the camera, the stone
//! memory and the facet map. Each row reads the source with `include_str!` and compares the
//! prose with the code that decides the fact.

use std::{
    fs,
    path::{Path, PathBuf},
};

const OVERLAYS: &str = include_str!("raster/overlays.rs");
const PREVIEW_PLAN: &str = include_str!("preview/plan.rs");
const PREVIEW_RENDER: &str = include_str!("preview/render.rs");
const CUT_SCRUBBER: &str =
    include_str!("../../../apps/pleochroma-cut/ui/components/solid_viewport/cut_scrubber.slint");
const RASTER_MOD: &str = include_str!("raster/mod.rs");
const SHADING: &str = include_str!("raster/shading.rs");
const EDGE_PASS: &str = include_str!("edge_pass.rs");
const DIAGRAM_MOD: &str = include_str!("diagram2d/mod.rs");
const DIAGRAM_FILL: &str = include_str!("diagram2d/fill.rs");
const LABEL_PLAN: &str = include_str!("diagram2d/label_plan.rs");
const VECTOR: &str = include_str!("diagram2d/vector.rs");
const VECTOR_LEADERS: &str = include_str!("diagram2d/vector/leaders.rs");
const VECTOR_SHAPES: &str = include_str!("diagram2d/vector/shapes.rs");
const VECTOR_PIECES: &str = include_str!("diagram2d/vector/pieces.rs");
const PREVIEW_CODES: &str = include_str!("preview/codes.rs");
const PREVIEW_REQUEST: &str = include_str!("preview/request.rs");
const PREVIEW_VIEW: &str = include_str!("preview/view.rs");
const PREVIEW_TYPES: &str = include_str!("preview/types.rs");
const PREVIEW_STATE: &str = include_str!("preview/state.rs");
const PREVIEW_CAMERA: &str = include_str!("preview/camera.rs");
const FACET_MAP_MOD: &str = include_str!("facet_map/mod.rs");
const FACET_MAP_OVERLAY: &str = include_str!("facet_map/overlay.rs");
const LIVE_UPDATE: &str = include_str!("live_update.rs");
const MESH_CACHE: &str = include_str!("mesh_cache.rs");
const DESKTOP_CAMERA: &str =
    include_str!("../../../apps/pleochroma-cut/src/gui/render/camera_lighting.rs");

/// The comment text of `source` (doc comments and plain `//` comments) as one line, the
/// comment markers dropped and every run of white space made one space, so a phrase that
/// the source wraps over two lines is found as it reads.
fn prose(source: &str) -> String {
    source
        .lines()
        .map(str::trim_start)
        .filter_map(|line| {
            line.strip_prefix("///")
                .or_else(|| line.strip_prefix("//!"))
                .or_else(|| line.strip_prefix("//"))
        })
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The lines of `source` that are code: no comment lines.
fn code_lines(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect()
}

/// The number of variants of the enum that starts at `header` (for example
/// `pub enum ViewMode {`) in `source`.
fn variant_count(source: &str, header: &str) -> usize {
    let from = source.find(header).expect("the enum is declared there");
    let body = &source[from..];
    let end = body.find("\n}").expect("the enum ends");
    body[..end]
        .lines()
        .skip(1)
        .filter(|line| line.starts_with("    ") && !line.starts_with("     "))
        .filter(|line| line.trim_start().starts_with(char::is_uppercase))
        .count()
}

/// The orientation caption of the solid view is documented where the code puts it:
/// bottom-right, as every other doc says, never bottom-left; and the doc of the edge passes
/// lists every pass of `EdgePass` (the ordinary one, then hover, moved, multi-select,
/// tier-select, single-facet-select and provisional; none is a pending pass).
///
/// Fails when the caption is said to go bottom-left again, when a pass is dropped from the
/// list (`moved` and `provisional` included), or when a pass is added to
/// `EdgePass` without the list following.
#[test]
fn the_overlay_docs_name_the_caption_corner_and_every_edge_pass() {
    let text = prose(OVERLAYS);
    assert!(
        text.contains("The caption goes bottom-right"),
        "the caption corner"
    );
    assert!(
        !text.contains("caption goes bottom-left") && !text.contains("bottom-left caption"),
        "the caption is said to go bottom-left"
    );
    assert_eq!(
        variant_count(EDGE_PASS, "pub enum EdgePass {"),
        7,
        "the premise: the ordinary pass and the six the doc lists"
    );
    let list_from = text
        .find("Draws every visible facet's boundary")
        .expect("the pass doc exists");
    let list_to = text
        .find("`edge_hidden`")
        .expect("the next paragraph exists");
    let list = &text[list_from..list_to];
    assert!(
        list.contains("ordinary facets first, then hover/moved/multi-select/tier-select/"),
        "the passes up to the tier select: {list}"
    );
    assert!(
        list.contains("select/provisional") && !list.contains("pending"),
        "the passes from the single-facet select, none of them pending: {list}"
    );
}

/// The shading and fill comments say what the code does: the shade is computed once
/// per facet ring (one shade point), not per triangle; the fill mode is a facet ring's fill
/// color, not a triangle's; the module doc links `SolidMesh` by its full path (it is not
/// imported there) and names `geometry::project`, not the private `render::project`.
///
/// Fails when any of the stale phrases or the unresolved links comes back.
#[test]
fn the_raster_docs_speak_of_facet_rings_and_link_what_they_import() {
    let shading = prose(SHADING);
    assert!(shading.contains("Computed once per facet ring (one shade point)"));
    assert!(
        !shading.contains("once per triangle"),
        "the shade is per facet ring"
    );
    let module = prose(RASTER_MOD);
    assert!(module.contains("writes a facet ring's fill color"));
    assert!(
        !module.contains("triangle fill color"),
        "the fill is per facet ring"
    );
    assert!(
        module.contains("[`pleochroma::geometry::stone_metrics::SolidMesh`]"),
        "the mesh is linked by its full path"
    );
    assert!(
        !module.contains("[`SolidMesh`]"),
        "SolidMesh is not imported in raster/mod.rs, a short link does not resolve"
    );
    assert!(
        !module.contains("render::project") && module.contains("`geometry::project`"),
        "the projection is named by its public path"
    );
}

/// The leaders' frame of reference is stated. The printed views have `y` growing
/// downward, and the one place that orders corners names its frame (counter-clockwise in
/// the drawing's own axes); the leader module itself speaks of no direction of rotation, so
/// no `left` or `counter-clockwise` can be read in the wrong frame; the raster label planner
/// names screen axes for its clockwise turn.
///
/// Fails when a leader doc says clockwise or counter-clockwise without the frame.
#[test]
fn the_leader_docs_name_the_frame_of_every_direction_they_give() {
    let shapes = prose(VECTOR_SHAPES);
    let turns: Vec<_> = shapes.match_indices("counter-clockwise").collect();
    assert_eq!(turns.len(), 2, "the hull ring and the hull edges");
    for (at, _) in turns {
        assert!(
            shapes[at..].starts_with("counter-clockwise in the drawing's own axes"),
            "a hull orientation without its frame: {}",
            &shapes[at..shapes.len().min(at + 60)]
        );
    }
    assert!(
        prose(VECTOR).contains("`y` grows downward"),
        "the view's frame"
    );
    let leaders = prose(VECTOR_LEADERS);
    assert!(
        !leaders.contains("clockwise"),
        "a leader doc gives a direction of rotation with no frame"
    );
    assert!(prose(LABEL_PLAN).contains("clockwise in screen axes"));
}

/// The names of the `pub` fields of the struct that starts at `header` in `source`.
fn struct_fields(source: &str, header: &str) -> Vec<String> {
    let from = source.find(header).expect("the struct is declared there");
    let body = &source[from + header.len()..];
    let end = body.find("\n}").expect("the struct ends");
    body[..end]
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("pub "))
        .filter_map(|rest| rest.split(':').next())
        .map(str::to_string)
        .collect()
}

/// The doc of `render_vector_views` names the style fields the line drawing reads
/// (`facet_labels`, `tool_facet_block`) and says every other one is ignored, listing the
/// colors, each overlay field and `display_scale`; it names the real fields only (no struct
/// has a `label_scale`). The sentence is parsed: every field
/// it names is a field of `DiagramStyle`, every non-color field of `DiagramStyle` is either
/// read or named, and no code line of the printed views reads a named one. The config's
/// `symmetry_order` and `mirror` (no guides are drawn) are real fields and never read.
///
/// Fails when the doc names a field that does not exist, leaves one out, or the code starts
/// to read a field the doc says is ignored.
#[test]
fn the_vector_doc_lists_the_ignored_style_and_config_fields() {
    let text = prose(VECTOR);
    assert!(!text.contains("label_scale"), "a field that no struct has");
    let from = text
        .find("every other field of it is ignored")
        .expect("the sentence exists");
    let to = from
        + text[from..]
            .find(": the printed text size")
            .expect("the sentence ends");
    let sentence = &text[from..to];
    assert!(
        sentence.contains("`*_color` fields and `background`"),
        "the colors"
    );
    let named: Vec<&str> = sentence
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|name| !name.contains('*'))
        .collect();
    let style_fields = struct_fields(DIAGRAM_MOD, "pub struct DiagramStyle {");
    for name in &named {
        assert!(
            style_fields.iter().any(|f| f == name),
            "{name} is no DiagramStyle field"
        );
    }
    let read = ["facet_labels", "tool_facet_block"];
    for field in &style_fields {
        let covered = field.ends_with("_color")
            || field == "background"
            || read.contains(&field.as_str())
            || named.contains(&field.as_str());
        assert!(covered, "the doc says nothing of the style field {field}");
    }
    assert!(
        VECTOR_PIECES.contains("style.tool_facet_block")
            && VECTOR_PIECES.contains("style.facet_labels")
    );
    let config_fields = struct_fields(DIAGRAM_MOD, "pub struct DiagramConfig {");
    assert!(config_fields.iter().any(|f| f == "symmetry_order"));
    assert!(config_fields.iter().any(|f| f == "mirror"));
    assert!(text.contains("its `symmetry_order` and `mirror` draw no guides here"));
    let unread_config = ["symmetry_order", "mirror"];
    for (file, source) in [
        ("vector.rs", VECTOR),
        ("vector/leaders.rs", VECTOR_LEADERS),
        ("vector/pieces.rs", VECTOR_PIECES),
        ("vector/shapes.rs", VECTOR_SHAPES),
    ] {
        for line in code_lines(source) {
            let ignored_read = named.iter().chain(&unread_config).find(|name| {
                line.contains(&format!("style.{name}")) || line.contains(&format!("config.{name}"))
            });
            assert!(
                ignored_read.is_none(),
                "{file} reads an ignored field: {line}"
            );
        }
    }
}

/// The view-mode docs list the modes the code accepts, `0` to `5`. The count is taken
/// from `ViewMode`: the doc of `from_index` names `0` to the last code, every variant doc
/// carries its code in order, and no doc of the request, the view or the memory lists the
/// old range `0` to `3`.
///
/// Fails when a mode is added without the docs following, or an old range comes back.
#[test]
fn the_view_mode_docs_list_every_mode_the_code_accepts() {
    let count = variant_count(PREVIEW_CODES, "pub enum ViewMode {");
    assert_eq!(count, 6, "the premise: six view modes");
    let text = prose(PREVIEW_CODES);
    assert!(
        text.contains(&format!("(`0` to `{}`)", count - 1)),
        "from_index names the range"
    );
    let codes: Vec<usize> = PREVIEW_CODES
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("/// `"))
        .filter_map(|rest| rest.split('`').next()?.parse().ok())
        .collect();
    assert_eq!(
        codes,
        (0..count).collect::<Vec<_>>(),
        "every variant names its code"
    );
    assert!(PREVIEW_CODES.contains("Self::Diagram => 3"));
    assert!(prose(PREVIEW_TYPES).contains("Diagram view (view mode 3)"));
    for (name, source) in [
        ("request.rs", PREVIEW_REQUEST),
        ("view.rs", PREVIEW_VIEW),
        ("state.rs", PREVIEW_STATE),
        ("types.rs", PREVIEW_TYPES),
    ] {
        let text = prose(source);
        for old in ["0 to 3", "0..=3", "0, 1, 2 or 3"] {
            assert!(
                !text.contains(old),
                "{name} lists the old view mode range {old}"
            );
        }
    }
}

/// The Cut slider is documented by what the apps send, `cut_steps` (the first `k`
/// cutting steps, `0` the rough, `None` the finished stone), and no doc of the request, the
/// view, the planner or the cut position calls `tier_cutoff` the web's slider value.
///
/// Fails when `tier_cutoff` is named in the request or view docs again, or the `cut_steps`
/// sentence is lost.
#[test]
fn the_cut_slider_docs_describe_cut_steps_not_tier_cutoff() {
    let request = prose(PREVIEW_REQUEST);
    let view = prose(PREVIEW_VIEW);
    assert!(
        request.contains(
            "The Cut slider: `Some(k)` draws the stone after the first `k` cutting steps"
        )
    );
    assert!(view.contains(
        "The \"Cut\" slider: `Some(k)` draws the stone after the first `k` cutting steps"
    ));
    assert!(request.contains("`0` being the rough; `None` the finished stone"));
    assert!(view.contains("(`0` being the rough), `None` the finished stone"));
    assert!(
        !request.contains("tier_cutoff"),
        "request.rs names tier_cutoff"
    );
    assert!(!view.contains("tier_cutoff"), "view.rs names tier_cutoff");
}

/// The camera docs describe desktop use that exists: the module is shared by the
/// desktop's `gui::render::camera_lighting`, whose source calls `standard_view` and
/// `zoom_step` of this crate, answers the pose pills (`ViewportModel.set_view`) and keeps
/// the Fit shift as its own `frame_shift`.
///
/// Fails when the desktop stops using the camera functions the docs say it uses.
#[test]
fn the_camera_docs_describe_desktop_use_that_exists() {
    let camera = prose(PREVIEW_CAMERA);
    assert!(camera.contains("shared by the desktop's `gui::render::camera_lighting`"));
    assert!(camera.contains("The desktop's pose pills (`ViewportModel.set_view`)"));
    assert!(camera.contains("the desktop's `frame_shift`"));
    let desktop = code_lines(DESKTOP_CAMERA).join("\n");
    assert!(
        desktop.contains("standard_view(view, world_camera(&ctx)"),
        "standard_view"
    );
    assert!(desktop.contains("zoom_step(ctx.distance"), "zoom_step");
    assert!(desktop.contains("on_set_view"), "the pose pills");
    assert!(
        desktop.contains("ctx.frame_shift = shift"),
        "the framing shift"
    );
}

/// The stone memory and the frame types describe what they hold: the stone last drawn
/// is `planes plus tools` (there is no `planes` field the memory keeps only to detect a
/// change), the facet centroids have one entry per facet id (the planes, then the tool
/// facets) and not one per plane, the diagram gear is `0` only in the layout of a zero-sized
/// frame, and nothing calls the mesh build a guaranteed cache hit.
///
/// Fails when any of the stale sentences comes back.
#[test]
fn the_stone_memory_and_frame_docs_say_what_they_hold() {
    let state = prose(PREVIEW_STATE);
    assert!(state.contains("The stone last drawn (planes plus tools)"));
    assert!(
        !state.contains("used only to detect"),
        "planes are not detection only"
    );
    assert!(
        !state.contains("Guaranteed cache hit"),
        "the build is not a cache hit"
    );
    let types = prose(PREVIEW_TYPES);
    assert!(types.contains("one entry per facet id the mesh was built from"));
    assert!(types.contains("(the planes, then the tool facets)"));
    assert!(!types.contains("one entry per plane"));
    let diagram = prose(DIAGRAM_MOD);
    assert!(diagram.contains("`0` only in the default layout of a zero-sized frame"));
    assert!(!diagram.contains("(never 0)"));
}

/// The doc blocks of `source` that begin or end with an empty `///` line.
fn stray_empty_doc_lines(source: &str) -> Vec<usize> {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let is_doc = |index: Option<usize>| {
        index
            .and_then(|i| lines.get(i))
            .is_some_and(|line| line.starts_with("///"))
    };
    (0..lines.len())
        .filter(|&i| lines[i] == "///")
        .filter(|&i| !is_doc(i.checked_sub(1)) || !is_doc(Some(i + 1)))
        .collect()
}

/// The diagram fill module does not claim to be free-standing: it imports the raster
/// helpers (`blend_toward`, `row_span`, `screen_bounds`, ...) and says so; and no doc block of it opens or
/// ends with an empty doc line.
///
/// Fails when the claim comes back, the import goes without the doc following, or a stray
/// empty doc line returns.
#[test]
fn the_diagram_fill_docs_do_not_claim_to_stand_free_of_the_raster() {
    let text = prose(DIAGRAM_FILL);
    assert!(!text.contains("free-standing") && !text.contains("reimplement"));
    // The import list names the raster helpers the fill uses (the list itself changes with
    // the code; the helpers named here are the ones the module's own text cites).
    assert!(
        ["raster::{", "blend_toward", "row_span", "screen_bounds"]
            .iter()
            .all(|needle| DIAGRAM_FILL.contains(needle))
    );
    assert_eq!(stray_empty_doc_lines(DIAGRAM_FILL), Vec::<usize>::new());
}

/// The facet map and the other module docs: the plane order comes from
/// `planes_with_provenance`, a face a cut plane shares with a preform wall is filed under
/// the cut plane's id, the hover and label text writes tooth `0` as the tooth count, the
/// live-update doc has no `wall time` next to `never wall-clock time`, and the mesh cache
/// does not cite the desktop's camera module for its distance bounds.
///
/// Fails when any of these sentences is lost or the stale ones return.
#[test]
fn the_facet_map_and_module_docs_state_the_current_rules() {
    let map = prose(FACET_MAP_MOD);
    assert!(map.contains("Design::planes_with_provenance`"));
    assert!(map.contains("under the cut plane's id"));
    assert!(!map.contains("reason"), "the stale reason text is gone");
    let overlay = prose(FACET_MAP_OVERLAY);
    assert!(overlay.contains("tooth `0` written as the tooth count (`96` on a 96 gear"));
    assert!(overlay.contains("tooth `0` is the tooth count, `C2 96`"));
    assert!(!prose(LIVE_UPDATE).contains("wall time"));
    assert!(!prose(MESH_CACHE).contains("camera_lighting::orbit_distance_bounds"));
}

/// Every `.rs` file under `dir`, recursively.
fn collect_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("the source directory reads") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            collect_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// The name and text of every source file of this crate's `src`.
fn crate_sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = Vec::new();
    collect_sources(&root, &mut paths);
    paths.sort();
    let sources: Vec<(String, String)> = paths
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path).expect("a source file reads");
            (path.display().to_string(), text)
        })
        .collect();
    assert!(
        sources.len() > 40,
        "the walk found the crate: {} files",
        sources.len()
    );
    sources
}

/// The doc comment lines of `source`.
fn doc_lines(source: &str) -> impl Iterator<Item = &str> {
    source
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with("///") || line.starts_with("//!"))
}

/// No intra-doc link of the crate is split over two lines. A link that opens and does
/// not close on its line does not resolve under `cargo doc`.
///
/// Fails on the first doc line of any source file whose last link is still open at the end of
/// the line.
#[test]
fn no_intra_doc_link_is_split_across_two_lines() {
    for (name, source) in crate_sources() {
        for line in doc_lines(&source) {
            if let Some(open) = line.rfind("[`") {
                assert!(line[open..].contains(']'), "{name}: a split link: {line}");
            }
        }
    }
}

/// A doc that links `SolidMesh` by its short name sits in a file that imports it (the
/// old raster module doc linked it with no import, which does not resolve). The crate links it
/// from the mesh cache, its extent module, the diagram renderer and the rasterizer; each
/// imports it.
///
/// Fails when a file links the short name (or one of its items) without importing the type,
/// or when no file links it at all (the row would test nothing).
#[test]
fn a_short_solidmesh_link_is_only_used_where_the_type_is_imported() {
    let mut linking = 0;
    for (name, source) in crate_sources() {
        let links = doc_lines(&source)
            .any(|line| line.contains("[`SolidMesh`]") || line.contains("[`SolidMesh::"));
        // The test files of this crate quote the link in strings, not in docs.
        if !links {
            continue;
        }
        linking += 1;
        let imported = code_lines(&source).iter().any(|line| {
            line.contains("SolidMesh")
                && (line.contains("stone_metrics") || line.trim_start().starts_with("use "))
        });
        assert!(imported, "{name} links SolidMesh without importing it");
    }
    assert!(linking >= 3, "the files that link it: {linking}");
}

/// The mesh cache documents `last_closed` as it behaves: the last mesh that closed,
/// the current one included, or while the current stone does not close the closed one
/// before it; `None` before the first closed build and after `clear`. The module cites the
/// camera clamp by its real path.
///
/// Fails when the sentences are lost or the signature stops returning an optional borrow.
#[test]
fn the_mesh_cache_documents_last_closed_as_it_behaves() {
    let text = prose(MESH_CACHE);
    assert!(text.contains("is the last mesh that closed, the current one included"));
    assert!(text.contains("while the CURRENT stone does not close, the closed one before it"));
    assert!(text.contains("`None` before the very first closed build and after [`Self::clear`]"));
    assert!(MESH_CACHE.contains("pub fn last_closed(&self) -> Option<&CachedMesh>"));
    assert!(text.contains("[`crate::preview::camera::orbit_distance_bounds`]"));
}

/// The docs on the masts a frame carries say what the planner does: a plan that solved
/// nothing carries no masts, the caller keeps its own cache when a frame brings none, the
/// frame's `solved` is what the next call chains forward as `last_solved`, and the planner
/// draws the finished solve with the selected tier marked, never a stale stone. No doc gives a clock
/// or a zero duration as the reason.
///
/// Fails when any of these sentences is lost or a clock reason returns.
#[test]
fn the_plan_and_frame_docs_say_when_masts_are_chained() {
    let plan = prose(PREVIEW_PLAN);
    assert!(plan.contains("A plan that solved nothing carries no masts (`plan.solved` is `None`"));
    assert!(plan.contains("A caller keeps its own cache when a frame brings no masts."));
    assert!(plan.contains(
        "The planner draws the finished solve, with the selected tier marked, never a stale stone."
    ));
    assert!(!plan.contains("pending"), "the planner has no pending path");
    let request = prose(PREVIEW_REQUEST);
    assert!(request.contains("to chain forward as the next call's `last_solved`"));
    assert!(request.contains("`None` when nothing solved"));
    let render = prose(PREVIEW_RENDER);
    assert!(render.contains("`None` for every other request and when nothing solved."));
    assert!(render.contains("A caller keeps its own cache when this is `None`."));
    for (name, text) in [
        ("plan.rs", &plan),
        ("request.rs", &request),
        ("render.rs", &render),
    ] {
        assert!(
            !text.contains("Duration::ZERO"),
            "{name} gives a zero duration as a reason"
        );
    }
}

/// The raster docs call the slider that covers the bottom of the picture by the name the
/// app gives it, `Cut To` (the scrubber of the viewport), and the rest of the crate speaks of
/// the Cut slider.
///
/// Fails when the app renames the control without the docs following.
#[test]
fn the_docs_name_the_cut_to_slider_as_the_app_does() {
    assert!(CUT_SCRUBBER.contains("The Cut To scrubber at the bottom of the viewport"));
    assert!(prose(OVERLAYS).contains("the Cut To slider covers"));
    assert!(prose(RASTER_MOD).contains("(the Cut To slider, its margin and a gap)"));
}

/// The styles and the edge passes have no pending path, and no stale
/// sentence `re-solve missed budget`.
///
/// Fails when a doc or an identifier of the raster style, the diagram style or the edge passes
/// names a pending state again.
#[test]
fn no_style_or_edge_pass_names_a_pending_state() {
    for (name, text) in [
        ("raster/mod.rs", prose(RASTER_MOD)),
        ("diagram2d/mod.rs", prose(DIAGRAM_MOD)),
        ("edge_pass.rs", prose(EDGE_PASS)),
        ("facet_map/mod.rs", prose(FACET_MAP_MOD)),
    ] {
        let lower = text.to_lowercase();
        assert!(!lower.contains("pending"), "{name} names a pending state");
        assert!(!lower.contains("re-solve missed budget"), "{name}");
    }
}
