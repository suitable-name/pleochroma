# pleochroma-cut — Settings File

The on-disk settings format: location, persistence guarantees, render quality,
and the remote endpoint. For everything else see [the README](../README.md).

## Settings File

Location, resolved by `settings::store::default_settings_path()`:

| Platform | Path |
|---|---|
| Windows | `%APPDATA%\pleochroma-cut\settings.toml` |
| macOS | `~/Library/Application Support/pleochroma-cut/settings.toml` |
| Linux/Unix | `$XDG_CONFIG_HOME/pleochroma-cut/settings.toml`, else `~/.config/pleochroma-cut/settings.toml` |
| (no variable names an absolute folder) | `./pleochroma-cut/settings.toml`, relative to the current directory |

An empty or relative value counts as not set.

Hand-rolled per-platform resolution (no `directories`/`dirs` crate), chosen to
avoid needing write access to the install directory (e.g. under `Program Files`
on Windows). The app writes TOML atomically through a temporary sibling file.
If `settings.toml` is a symbolic link, the file it points to is updated and the link stays.
Each session saves its changes against the latest settings on disk. Several
windows can be open at once. Each saves only what it changed. When two windows
change the same setting, the later save wins; lists such as the recent files are
joined. A saved lighting or camera rig that one window changed and another
deleted stays. Two different camera rigs or saved lightings of one name: the one
that was saved first keeps the name, and the other window asks for another name.
The remote coordinator is replaced as a whole, address and certificates
together. When you change or remove a coordinator and another window has stored
a different one meanwhile, this window takes that one over and asks you to save
again.

Missing keys use their defaults. A value that cannot be read (a wrong type, an
unknown word) uses its default too. The app names it at start and keeps a copy of
the original file beside it (`settings.toml.corrupt-...`). The value stays in the
file until you change that setting in the app. A camera rig with such a value is
not offered. A file that is not valid TOML, or whose `settings`, `presets` or
`rig_profiles` has the wrong shape, starts a session with saving paused and a
recovery notice. For corrupt
files, the app attempts to verify a sibling backup before it offers to enable
saving. The original remains in place until the backup and replacement checks
succeed. If the file is deleted while the app runs, the next save writes it again.
If it becomes unreadable, the same recovery notice appears; once the file is
repaired, saving goes on without a restart. If a final settings flush fails, the window stays open. **Close Anyway**
acknowledges that recent settings changes may be lost.

**Unknown keys.** A key the app does not know is ignored and stays in the file. A save changes only the keys whose values changed. One key is removed: `remote_workers`, whose first entry becomes `[settings.remote]`.

**Settings of `diagram-gui`.** When the app has no settings file of its own, it
copies the one in the folder `diagram-gui` beside its own folder. It never
overwrites a file; a file that cannot be read, or a
failed copy, is logged, and the app starts with its defaults.

Example of what the file looks like:

```toml
[settings]
target_samples = 256
max_bounces = 12
exposure = 1.0
light_yaw_deg = 48.0
light_pitch_deg = 72.0
lighting_rig = "Light tent + black cards"
camera_yaw = 0.35
camera_pitch = 1.15
camera_distance = 2.4
selected_material = "Diamond"
denoise_enabled = true
contribute_to_final_picture = true
payload_encoding = "auto"
remote_batch_lanes = 4
remote_batch_lanes_user_set = false
remote_preview_batch_size = 10
surface_glare = 1.0
import_preview_choice = "ask"

[settings.remote]
export_transfer = "FullData"
live_transfer = "FullData"

[settings.remote.connection]
name = "Coordinator"
address = "10.0.0.5:7878"
cert_dir = "C:/Users/me/pleochroma-certs"
transfer_mode = "LiveProgressive"
cadence_ms = 500
preview_scale = "Quarter"

[[presets]]
name = "Studio Softbox"
built_in = true
light_yaw_deg = 48.0
light_pitch_deg = 54.0
exposure = 1.0
lighting_rig = "Gem Studio Ring Lights"
camera_distance = 2.4
```

### Live View Quality

`quality_preset` is the choice in the Render tab. Draft, Balanced and High stand
for the numbers below. The old value `"High / Quality"` reads as High.
`custom` uses `custom_quality`, a table with `samples`, `width`, `height` and `bounces`.

| Preset | Samples | Width | Height | Bounces |
|---|---|---|---|---|
| Draft | 64 | 640 | 480 | 12 |
| Balanced | 256 | 800 | 600 | 12 |
| High | 1024 | 1280 | 720 | 24 |

The values in use are always `target_samples`, `render_width`, `render_height`
and `max_bounces`; when they do not match the stored preset, the app shows the
preset they match, or Custom.

`target_samples` is how many samples per pixel the progressive accumulation
converges to before it stops. It is limited to 8 to 1024 and otherwise used as
written. The slider moves in powers of two: it drags an **exponent**, not the
count — `2^3 = 8` up to `2^10 = 1024` (`gui::render::sample_scale`). Noise falls
as `1/sqrt(N)`, so a linear 8..1024 control would spend roughly 97% of its travel
above 32 spp, where each step barely changes anything visible.

`target_samples` is also the one target for a live image rendered with a
coordinator: local and remote samples count toward it together. The old
`remote_render_samples` key is ignored and stays in the file on save.

### Surface Glare

`surface_glare` (`0.0..=1.0`, default `1.0`) scales the white mirror image of the
light on a polished surface -- the cross-polarized look; the Lighting tab's "Surface Glare"
slider drags it as a percent in steps of 5. `1.0` is the unscaled render, `0.0` keeps
only light that entered the stone. It applies to the built-in lighting presets, never
to an HDR map, and follows into the live view, workers and exports (it rides
`SceneState::surface_glare`). The metrics, tilt curves and library preview
images never read it. The key is optional (a file without it loads `1.0`) and a
hand-edited value outside the range loads as the nearest valid one (NaN as `1.0`).
It is part of every saved lighting (`LightingPreset::surface_glare`; a preset without the key
loads `1.0`) and of a design's stored lighting.

### Stone Shadow

`stone_shadow` is a boolean, default `false`. The "Stone Shadow" switch in the
Lighting tab makes the stone cast a shadow and colored caustics onto
the tray touching its culet. It needs a studio light with a backdrop; it dims with
an HDR map, As Lit or "Contrast View (ASET-Style)". It persists globally, in saved
lighting, and in each design's stored lighting. A file or row without the key loads it
as off. Live viewing builds a Preview map in the background and restarts accumulation
when it arrives. Camera moves reuse the map; light changes rebuild it. Exports, jobs,
final images, batches and the passes of an adaptive export build Final quality before
tracing. Workers compute their own maps, Preview for a live view request
and Final for the rest (`SceneState::stone_shadow`). Tilt videos draw it; the tilt hover
preview omits it.

### Tray Reflection

`tray_reflection` is a number from `0.0` to `1.0`, default `0.0` (off). The "Tray Reflection"
slider in the Lighting tab, under "Stone Shadow", makes the tray under the stone a
glossy surface; the value is its head-on reflectance (the slider shows 0 to 100 %, "Off" at 0).
About 4 % looks like black acrylic or glass, which with the Black backdrop gives the classic
jewelry-photo look; 100 % is a mirror. Glancing views reflect more than head-on ones. What the
surface does not reflect is the ordinary tray, including the Stone Shadow when that is on, and
the stone appears mirrored in it. It has the Stone Shadow's scope: it needs a studio light with a
backdrop, and the row dims with an HDR map, As Lit or "Contrast View (ASET-Style)", showing the
Stone Shadow row's notes ("(not used with an HDR map)", "(needs a backdrop)", "(not used with
this light)"). It persists globally, in saved
lighting, and in each design's stored lighting; a file or row without the key loads it as off.
The path cache does not serve it; a note says so. Spectral GPU rendering leaves the render to the processor when the card
cannot run it; Ray-Traced GPU rendering always runs it. Tilt videos draw it; the tilt hover preview omits
it ("Tilt views do not show the tray reflection."). Workers build the mirror themselves
(`SceneState::tray_reflection`).

### Stone Pose

`stone_pose` is `[tilt, turn, spin]` in degrees, default `[0.0, 0.0, 0.0]` (the stone as
designed). The "STONE POSE" group in the Lighting tab, the Alt+drag and
Ctrl+Shift+drag gestures in the Design picture, **Face the Camera** and **Product Shot** set
it; the Design picture, exports and queued jobs draw the stone in it. Tilt is
limited to `0.0..=180.0` on load, turn and spin are wrapped into `0.0..360.0`, and a component
that is not a number loads `0.0`. The Diagram, tilt views and tilt videos, the metrics and the
library preview images always show the stone as designed. It persists globally, so the stone is
posed again after a restart, and the Lighting tab's **Reset This Tab** sets it back to
`[0.0, 0.0, 0.0]`; **Reset Camera** leaves it. Workers draw the same pose
(`SceneState::stone_pose`).

### Head Shadow

`head_shadow_deg` (`0.0..=30.0`, default `16.0`) is the angular radius, in degrees, of
the viewer's head shadow on the lit lighting rigs (light tent and its variants, grading
tray, daylight sky); `0.0` turns it off. The Lighting tab's "Head Shadow" slider drags it in whole
degrees. The Studio rigs and an HDR map ignore it. It follows into the
live view, workers and exports (it rides `SceneState::head_shadow_deg`,
and `RenderContext::head_shadow_deg` into the scene identity, so a change restarts
accumulation). The key is optional (a file without it loads `16.0`) and a hand-edited
value outside the range loads as the nearest valid one (NaN as `16.0`). The on-screen
brilliance, windowing and extinction figures follow the slider under the lit presets;
the Optimize and Retarget searches always score with the default 16 degrees. It is part
of every saved lighting and of a design's stored lighting (`head_shadow_deg`; a row or preset
without the key loads `16.0`).

### Bounce Cap

`max_bounces` is independent of the sample count. It is limited to 1 to 128. Default 12; the Render tab offers
4 / 8 / 12 / 24 / 64 / 128. Measured with `crates/pleochroma/examples/bounce_cost.rs`:
a cap of 1024 costs only 1.3-1.4x the wall time of 12 on CPU (paths are short-tailed,
median 4 bounces, and only 0.03% reach 128), while the hardest material converges to
95.6% at 24, 99.5% at 64 and 99.99% at 128. Nothing above 128 is offered because
nothing measurably changes past it.

The controls display a custom bounce count exactly, including values such as
20. The live view also displays exact custom sample counts and dimensions such
as 3840 × 2160. Live resolution has a pixel budget of 8,294,400 and each axis
supports up to 8192 pixels. Export accepts up to 8192 pixels per axis. The app
lists adjusted settings fields when it corrects a value during startup. Closing
that note stores the adjusted values; until then the file keeps its own text. A
value that could not be read is not written over by that.

### Side Panel, Output Defaults and Stone Effects

Keys written by the side panel (Tiers / Stone / Lighting / Render).

| Key | Values | Default |
|---|---|---|
| `design_panel_folded` | `true` / `false`: the panel folded to its rail; a file without the key loads it expanded | `false` |
| `design_panel_tab` | `0` Tiers, `1` Stone, `2` Lighting, `3` Render | `0` |
| `migrated_stone_effects` | `true` / `false` | `false` for a file without the key, `true` on a brand-new install |
| `[settings.update_check]` | `enabled` (`true` / `false`; absent = not asked yet), `last_check_unix` (seconds), `skipped_version` (`"0.7.3"`) | not asked, never checked, none skipped |
| `[settings.output.still]` | `engine`, `size_preset`, `custom_width`, `custom_height`, `sample_exponent`, `bounces`, `color_space_index`, `compute`, `transfer`, `adaptive_sampling`, `target_noise_index`, `path_cache`, `keep_path_cache` | the still export's defaults (the boxes are `false`). Adaptive sampling is an optional build feature (`adaptive-sampling`): every build reads and writes `adaptive_sampling` and `target_noise_index` unchanged, but only a build with the feature shows or uses them |
| `[settings.output.tilt_video]` | `engine`, `resolution_preset`, `custom_width`, `custom_height`, `sample_exponent`, `bounces`, `color_space_index`, `transfer`, `filename_template`, `start_angle_deg` / `end_angle_deg` (-90..90), `step_millionths_deg` (10000..5000000, so 0.01°..5°; a file that has only `step_hundredths_deg` is read too), `fps_index` (`0` 24, `1` 30, `2` 60), `axes` (chosen axes `0`..`3`; empty = the chart's axis), `quarter_turn`, `show_values`, `metric_brilliance`, `metric_windowing`, `metric_extinction`, `metric_tilt_brilliance`, `metric_angle`, `keep_frames`, `stone_shadow` and `tray_reflection` (the section's Stone Shadow and Tray Reflection switches, both off by default), `adaptive_sampling` (same rule as in `[settings.output.still]`), `target_noise_index`, `path_cache`, `keep_video_cache` (Keep Path Cache for This Video) | the tilt video's defaults (the boxes are `false`) |

**Output defaults.** `[settings.output]` is what the Export and Tilt Video dialogs open
with. Both tables and every field are optional (a file without them loads the defaults),
and the values are limited to what their controls allow when read. Starting an export or
a tilt video, adding one to the queue, and closing the Export or Tilt Performance dialog
write the values back, so the dialogs open as you left them. A
`transfer` of nothing follows the remote endpoint's `export_transfer`. The tilt video's
compute pill stays in `tilt_video_compute_target`. Still dimensions range from
16 to 8192 pixels per axis. Custom video dimensions range from 128 to 8192 and
are rounded down to even pixels for encoding.

**Stone effects and width (migration).** The stone's width and its four material effects
(inclusion haze, crystal axis, frosted girdle, edge rounding) are stored in each design
(`girdle_diameter_mm` and the optional `[render_effects]` table of the `.psdd`
file). The app-level keys `stone_width_mm`, `inclusion_sigma_s`,
`c_axis_override_enabled`, `c_axis_tilt_deg`, `c_axis_azimuth_deg`, `girdle_frosted` and
`edge_rounding_radius` stay in the file and are not read for rendering. If any of
them is off its default and `migrated_stone_effects` is `false`, they are applied once,
as one undo step, to the first design opened that has neither a `[render_effects]` table
nor a girdle width; then `migrated_stone_effects` becomes `true` and they are ignored.

**Saved lighting.** `[[presets]]` entries also carry `surface_glare`, `backdrop`,
`stone_shadow`, `tray_reflection` and `head_shadow_deg`. Every entry has `name`,
`light_yaw_deg`, `light_pitch_deg`, `exposure`, `lighting_rig` and `camera_distance`;
`env_map_path` is the HDR map it was saved with. `built_in` marks a lighting of the
program, `export_usable` one that the export dialog offers, `product_shot` one that also
lays the stone out as **Product Shot** does. `pleochroma_preset_id` identifies the entry
when it is renamed; leave it as it is. A preset without `surface_glare`, `backdrop`,
`stone_shadow`, `tray_reflection` or `head_shadow_deg` loads `1.0`, `"White"`, `false`,
`0.0` or `16.0` for it, so applying a saved lighting sets the whole look. Entries also carry
the map rotation
(`env_map_yaw_deg`, `env_map_follows_camera`, defaults `0` and `false`), which reaches fan-out
exports, render jobs (format 6 for a turned HDR scene), remote renders and tilt videos the way
the live view uses it. A lighting saved with the camera view (`camera_yaw`, `camera_pitch`,
`camera_roll`) also carries `camera_pan` and `stone_pose`; applying a view without the
pan key centers the stone, and applying a lighting saved without the camera leaves the camera,
pan included, where it is. The stone pose follows the same rule as the camera: a lighting saved
without the camera pose leaves the current stone pose alone, a lighting with a camera pose but
no `stone_pose` (the built-in Grading tray, a view without the key) stands the
stone as designed, and a design's own stored lighting never holds one. A newly saved lighting is
named "<rig> - <date>" by default. Preset names are trimmed. When two stored names
differ only in spaces at their ends, the app gives the extra entry a numeric
suffix and keeps its settings.

### Temporary Design Library

When the requested design library cannot open, or has not answered yet, the app
asks before creating a temporary library. The status banner remains visible for the session. Use
**Export Library Copy...** to save a standalone SQLite copy, including the latest
committed work, under a new name. The banner also lets you retry the original
location. A library that answers after you chose the temporary one does not
replace it; the banner says that a restart opens it. Closing an active temporary library requires confirmation because its
session files are removed. A failed or cancelled export leaves the work in the
temporary library.

### Interface Preferences

Edit > Preferences... (Ctrl+Comma) writes these top-level keys; the
[manual chapter](manual/17-preferences-and-accessibility.md) explains the settings of the standard
program, and [special-builds.md](special-builds.md) those of adaptive sampling and the path cache.

| Key | Values | Default |
|---|---|---|
| `ui_mode` | `"simple"` or `"advanced"` | `"advanced"` for a file without the key; `"simple"` on a brand-new install |
| `first_run_tour_done` | `true` / `false` | `true` for a file without the key; `false` on a brand-new install |
| `tutorials_completed` | list of tutorial ids | empty |
| `ui_scale_percent` | `0` (Automatic) or one of 75, 90, 100, 110, 125, 150, 175, 200 | `0` |
| `tilt_average_range_deg` | 15, 20, 30, 45, 60 or 90: how far from table up the displayed tilt averages (Compare, the Baseline figures) reach, in degrees each way; the scoring tools always rate all tilts to 90; a missing key or any other value loads as 90 | `90` |
| `high_contrast` | `true` / `false` | `false` |
| `large_handles` | `true` / `false` | `false` |
| `adaptive_viewport` | `true` / `false`: Adaptive Sampling in the Viewport; every build reads and writes it, only a build with the optional `adaptive-sampling` feature shows or uses it | `false` |
| `path_cache_viewport` | `true` / `false`: Speed Up Still Views With a Path Cache; read and written, but not used while the app renders with exit collection (the switch is not shown then) | `false` |
| `instant_lighting` | `true` / `false`: Instant Lighting Changes in the Ray-Traced View | `false` |
| `path_cache_disk_limit_gb` | The most disk space kept path caches may use, in GB (1 to 100000) | `50` |
| `manipulate_snap_off` | `true` / `false` | `false` |
| `slice_symmetric` | `true` / `false` | `true` |
| `show_crystal_axis` | `true` / `false` | `false` |

**New install versus existing install.** Only an *absent* settings file is a brand-new
install: it starts in the Simple interface with the welcome tour still to come. A file
that exists but lacks these keys, and a file that
could not be read, belong to someone who already uses the app, so they load `"advanced"`
with the tour marked done -- nobody loses controls or gets a tour they did not ask for.
An unfamiliar `ui_mode` word loads as `"advanced"`. A file that is empty counts as damaged.
A file without a `[settings]` table is read like one with an empty table.

**UI scale.** `ui_scale_percent` is read once, at the very start of the program
(`settings::store::peek_ui_scale_percent`), and handed to the windowing layer as
`SLINT_SCALE_FACTOR` (for example `1.25`) before the first window exists, so a change
needs a restart. If you set `SLINT_SCALE_FACTOR` yourself, your value wins. A value that is
not offered (a hand-edited `133`, say) loads as `0`, Automatic.

**Snap and Slice.** `manipulate_snap_off` is the Solid view's Snap pill and
`slice_symmetric` is the Slice tool's Symmetric pill; both are remembered. Whether the
Slice tool itself is on (`slice_mode`) is deliberately not saved: it changes what a
left-drag does, so every session starts with it off.

**Crystal Axis display.** `show_crystal_axis` is the Solid view's Crystal Axis pill, which
draws the stone's crystal axis over it. It is remembered. The app also switches the pill on
for the rest of a session, without saving it, the first time you set an axis or open a
planned stone that came with one; switching it off yourself keeps it off. Chapter 25 of the
manual describes the axis.

**Faceting Machine.** `faceting_machine` is a table with `arm_offset_deg`, `lap_radius_mm`, `mast_distance_mm`, `sweep_inner_mm` and `sweep_outer_mm`: how the cutter's machine moves the stone over the lap, which gives the scratch direction of a polished facet (Chapter 26 of the manual). It is a per-user preference and is never saved in a design. It is written only when it differs from the plain machine (arm at the lap center, a 100 mm lap, a sweep from 40 to 80 mm).

### Other Top-Level Keys

The remaining keys of `AppSettings` (`settings/model/app_settings.rs`). Every one is
optional: a file without it loads the default shown.

| Key | Values | Default |
|---|---|---|
| `quality_preset` | `"draft"`, `"balanced"`, `"high"`, `"custom"`: see "Live View Quality" | `"balanced"` |
| `custom_quality` | the numbers of Custom, see "Live View Quality" | absent |
| `target_samples` | samples per pixel of the live view, 8 to 1024 | `256` |
| `max_bounces` | 1 to 128, see "Bounce Cap" | `12` |
| `exposure` | 0.2 to 5 | `1.0` |
| `light_yaw_deg` | degrees, wrapped into 0 to 360 | `48.0` |
| `light_pitch_deg` | degrees, about 8.6 to 88.8 | `72.0` |
| `lighting_rig` | name of the lighting | `"Light tent + black cards"` |
| `camera_yaw` | radians | `0.35` |
| `camera_pitch` | radians | `1.15` |
| `camera_roll` | radians | `0.0` |
| `camera_distance` | distance of the camera from the stone | `2.4` |
| `stone_pose` | `[tilt, turn, spin]` in degrees, see "Stone Pose" | `[0.0, 0.0, 0.0]` |
| `selected_material` | name of the material | `"Diamond"` |
| `denoise_enabled` | `true` / `false`: the live view is denoised | `true` |
| `surface_glare` | `0.0` to `1.0`, see "Surface Glare" | `1.0` |
| `head_shadow_deg` | `0.0` to `30.0`, see "Head Shadow" | `16.0` |
| `ray_trace` | table with `live_taps` and `fire`, see "Ray-Traced View" | taps 8, fire on |
| `remote` | table, see "Remote Endpoint" | absent |
| `contribute_to_final_picture` | `true` / `false`, see "Remote Endpoint" | `true` |
| `payload_encoding` | see "Remote Endpoint" | `"auto"` |
| `remote_batch_lanes` | 1 to 32, see "Remote Endpoint" | `4` |
| `remote_batch_lanes_user_set` | `true` / `false`, see "Remote Endpoint" | `false` |
| `remote_preview_batch_size` | 1 to 32, see "Remote Endpoint" | `10` |
| `import_preview_choice` | see "Remote Endpoint" | `"ask"` |
| `thumbnail_renderer` | see "Preview Image and Output Renderers" | `"PathTraced"` |
| `thumbnail_backdrop` | see "Preview Image and Output Renderers" | `"Grey"` |
| `stone_folds_open` | the open cards of the Stone tab as a sum of 1 Crystal Axis, 2 Girdle & Edges, 4 Clarity, 8 Structure | `0` |
| `gestures_seen` | `true` once the mouse gestures card has been shown | `false` |
| `figures_folded` | `true` / `false`: the figures card is folded to one line | `false` |
| `material_reference_sort_column` | index of the sorted column of the Material Reference | `0` |
| `material_reference_filter` | index of its filter chip | `0` |
| `material_reference_sort_descending` | `true` / `false` | `false` |
| `material_reference_query` | its search text | empty |
| `material_reference_dispersion_bg` | `true` shows the B-G dispersion, `false` F-C | `true` |
| `render_body_color_bands` | up to 16 rows `[center_nm, width_nm, amplitude_per_mm]` | absent |
| `render_body_color_variant` | table with `key`, `label`, `material`, `unit`, `reference_path_mm` and `tensor`; wins over the other two color keys | absent |
| `faceting_machine` | see "Faceting Machine"; written only when it differs from the plain machine | the plain machine |
| `radv_scheduler_workaround` | `"on"` or `"off"`, see "Linux notes" in the README; absent means not asked | absent |
| `inclusion_sigma_s`, `c_axis_override_enabled`, `c_axis_tilt_deg`, `c_axis_azimuth_deg`, `girdle_frosted`, `edge_rounding_radius`, `stone_width_mm` | see "Stone effects and width" | zero and `false` |
| `render_width`, `render_height` | live render size in pixels (the Render tab offers 640x480, 800x600, 1280x720, 1920x1080; a hand-edited size still loads) | `800`, `600` |
| `camera_pan` | `[x, y]`: where the stone sits in the live picture, in image half-heights (x right, y up, in the picture's axes after `camera_roll`); a middle-button or Ctrl+left drag in the 3D views moves it, and the reset view and the preset views center the stone again. Each component is limited to `-4.0..=4.0` on load, and one that is not a number loads `0.0` | `[0.0, 0.0]` |
| `backdrop` | `"AsLit"`, `"Grey"`, `"White"`, `"Black"`: the lit tray under the stone, seen around and through it (As Lit = the lighting's own ground) | `"White"` |
| `stone_shadow` | `true` / `false`: the stone's shadow and colored caustics on a studio backdrop | `false` |
| `tray_reflection` | `0.0` to `1.0`: the head-on reflectance of the tray under the stone (about `0.04` = black acrylic, `1.0` = mirror); `0.0` is off | `0.0` |
| `live_compute_target` | `"LocalOnly"`, `"RemoteOnly"`, `"Both"` (does nothing without a configured remote) | `"Both"` |
| `local_compute_target` | `"Cpu"`, `"CpuGpu"`, `"Gpu"` | `"CpuGpu"` |
| `local_preview_scale` | `"Off"`, `"Half"`, `"Quarter"`: resolution while the camera moves, full size once it settles | `"Off"` |
| `tilt_video_compute_target` | `"Local"`, `"Remote"`, `"Both"` (the tilt video's Compute pill) | `"Both"` |
| `plan_time_limit_secs` | seconds; the Rough planner's Scan Plan Time Limit, `0` is no limit; a value above `86400` counts as `86400` | `120` |
| `color_search_budget` | how many trial recipes one search of a color pick may try (the Search Budget field under Pick Color in the Gem Material Editor); `0` is no limit, any other value below `2000` counts as `2000` | `40000` |
| `color_search_max_elements` | `1` to `8`: the most elements the search of a color pick combines in one recipe (the Maximum Elements box under Pick Color in the Gem Material Editor); a value outside the range counts as the nearest one inside it | `3` |
| `env_map_path` | path of the last loaded Radiance `.hdr` map; empty means the built-in lighting | empty |
| `env_map_yaw_deg` | `0` to `360` degrees: how far the loaded HDR map is turned around the stone (the "Map Rotation" slider, or a right-drag in the live view); a hand-edited value wraps into the range, NaN loads `0`; the key is left out when it is `0` | `0` |
| `env_map_follows_camera` | `true` / `false`: the "Turns with the Camera" switch. On, the map's yaw gets the camera yaw added, so the map stays fixed relative to the view and the stone orbits under it; off, the map is fixed in the room. The key is left out when it is `false` | `false` |
| `preview_size`, `preview_spp` | square size in pixels and samples per pixel of the library's front/top preview images | `160`, `256` |
| `export_directory` | folder every high-resolution export writes into; empty means not chosen yet (the next export asks) | empty |
| `last_import_directory` | folder the `.asc` pickers open in; empty leaves the OS default | empty |
| `export_filename_template` | export filename template | `gem_export_{material}_{width}x{height}_{spp}spp_{timestamp}` |
| `library_panel_collapsed` | `true` / `false`: the left library panel folded to a rail | `false` |
| `solid_view_mode` | `0` Solid, `1` Path-Traced, `2` Solid + Path-Traced, `3` Diagram, `4` Ray-Traced, `5` Solid + Ray-Traced | `0` |
| `editor_auto_solve_budget_ms` | milliseconds; a design whose last solve was quicker is re-solved automatically after an edit, `0` turns auto-solve off | `300` |
| `editor_dock_width`, `editor_inspector_height` | size of the side panel and of the inspector, in logical pixels | `640.0`, `340.0` |
| `editor_inspector_collapsed`, `editor_tier_table_collapsed` | `true` / `false`: which sections of the Tiers tab are folded | `false` |
| `editor_layout_touched` | `true` once you have changed the layout of the Tiers tab | `false` |
| `recent_native_files` | up to 10 design file paths (`.psdd`), most recent first | empty |
| `suppressed_confirmations` | keys of the confirmation prompts you ticked "Don't ask again" on | empty |
| `render_body_color_override` | three absorption numbers (each limited to 0..=10) for the Stone tab's color of a view that does not show the open design; absent means "Material default" | absent |

Below these keys the file holds the lists `[[presets]]` (saved lightings) and
`[[rig_profiles]]` (camera rigs, written by the app).

**The view mode is saved but not restored.** `solid_view_mode` is written whenever you change
the mode, but startup does not apply it (`gui/startup_settings.rs`): the picture always starts
in Solid mode.

### Remote Endpoint (`RemoteEndpoint`)

The viewer has exactly one remote: `remote: Option<RemoteEndpoint>`, an
`pleochroma-worker serve` coordinator (rendering through joined workers, its own
`--render` lane, or both). `address` is the coordinator's viewer port (7878 by
default), never a joined worker's.

```rust
pub struct RemoteEndpoint {
    pub connection: WorkerSettings,
    pub export_transfer: ExportTransfer, // FullData (default) | FinalPicture
    pub live_transfer: LiveTransfer,     // FullData (default) | FinalPicture
    pub addresses: Vec<String>,          // host:port list tried in order; empty = just connection.address
    pub enroll_port: u16,                // enrollment port from the pairing link; 0 = not paired by link
    pub fixed_name: bool,                // paired by link: its certificate is accepted under the fixed coordinator name at any address
}

pub struct WorkerSettings {
    pub name: String,
    pub address: String,             // "host:port"
    pub cert_dir: String,            // directory holding ca.pem / client.pem / client.key
    pub transfer_mode: TransferMode, // LiveProgressive | FinalOnly
    pub cadence_ms: u32,             // 1 to 5000, default 500; clamped UP to the worker's advertised floor
    pub preview_scale: PreviewScale, // Full | Half | Quarter | Custom(1..=100)
}
```

`cert_dir` should point at exactly what `pleochroma-worker cert issue-client --dir
<pki-dir> --name <label> --out <bundle-dir>` writes — `ca.pem`, `client.pem`,
`client.key` in one directory (see `pleochroma-worker`'s README). Load-balancing
over several machines is the coordinator's job, not the viewer's. Render
width/height is **not** part of the endpoint — it's session-wide, since the remote
(and the local CPU path) must agree on it for the summed samples to actually
compose correctly.

`export_transfer` is the default of the export dialog's and the tilt video's
"Transfer" choice; `live_transfer` is the Render tab's Live Transfer (shown read-only there and
edited in the Remote Coordinator dialog, where "Live Transfer" is one
three-way control: progressive, full data when finished, final picture) -- see
[remote-rendering.md](remote-rendering.md) for what "final picture" does.

`contribute_to_final_picture` (default `true`, top-level, not on `RemoteEndpoint`)
is the Render tab's "Final-Picture Exports: This Machine Renders a Share Too"
switch: with a remote configured and `export_transfer`/the tilt video's own
"Transfer" pill at `FinalPicture`, the viewer's own idle CPU/GPU traces a share of
the sample budget alongside the remote and uploads it as one `CONTRIBUTION`, which
the coordinator folds in before tone-mapping. Only takes effect when the export's
"Compute" choice is **Local + Remote**; a scene mismatch or an HDR map the local tracer can't
resolve identically silently falls back to a remote-only picture instead of
refusing the export.

`payload_encoding` (default `"auto"`, top-level) is how the viewer compresses what it
uploads to a coordinator -- today the `CONTRIBUTION` of a final-picture export (its own
share of the samples). `"auto"` follows the measured speed of the link (zstd or LZ4 on a
slow one, raw on a fast one or a loopback coordinator), starting each connection from the
speed last measured to the same coordinator address; `"raw"`, `"lz4"`, `"zstd"` (level 1)
and `"zstd:LEVEL"` (1 to 22) pin one encoding on every link. A missing key loads as
`"auto"`, and an unreadable value loads as `"auto"` with a warning rather than failing the
file. It is read from the file at startup (there is no dialog control), so restart after
editing it. The coordinator's own choice for what it sends the viewer is
`pleochroma-worker serve --payload-encoding`.

`import_preview_choice` (default `"ask"`, top-level; `"full"`, `"solid"`, `"ray"` or `"skip"`) is
the remembered answer to the question asked after an import about generating library
preview images, stored by the question's "Remember My Choice" box. The Preferences row "Previews
After an Import" shows and changes it. `"ray"` makes quick local Ray-Traced drafts; these never satisfy the persistent preview renderer choice.

`remote_batch_lanes` (default `4`, top-level, limited to 1..=32 on load and on set) is
the Remote Coordinator dialog's "Remote Lanes for Batches" spin box: how many pictures
(preview images) or designs (tilt curves, RI ranges) a library batch keeps on the
coordinator at once, one remote dispatcher per lane. Read when a batch starts. Against a
coordinator, keep it at or below the coordinator's `--jobs-per-viewer` (default 8):
requests beyond that wait in its per-viewer queue. A preview that waits there without
progress for more than 60 s is given up by the desktop (drawn here under
"Local + Remote", counted as failed under "Remote Only"). A design of the other two
batches waits for its answer; when the coordinator says that it is busy, the batch asks
again a little later.

`remote_batch_lanes_user_set` (default `false`, set to `true` by the spin box) records
that the user chose a lane count. Until then a preview batch against a remote GPU worker
uses 1 dispatcher instead of `remote_batch_lanes` (a CPU worker keeps it); so does a
coordinator that takes batches: the batched requests below keep the GPU busy on one
connection. The first connection of the batch tells which it is; the other dispatchers start
after it. `remote_preview_batch_size`
(default `10`, limited to 1..=32) is the "Pictures per Preview Request" spin box: how many
pictures one `BatchRenderRequest` carries at most. A dispatcher keeps as many pictures
outstanding on one persistent connection as the worker's batch credits (the `batch_credits`
of its `WELCOME`) allow, whole designs per request, and sends again as pictures are answered.
The worker delivers each picture as it finishes. A coordinator takes batches too and
spreads the pictures over its render computers; one that grants no credits is sent a picture
at a time.

**Migration.** A file with a `[[settings.remote_workers]]` list and no `remote`: the first entry
becomes `remote`; the others are dropped, and a notice at the start names them. The next save
removes the list.

## Ray-Traced View

Ray-Traced is an explicit view choice; startup still opens the picture in Solid. The existing `solid_view_mode` stores 0 Solid, 1 Path-Traced, 2 Solid + Path-Traced, 3 Diagram, 4 Ray-Traced or 5 Solid + Ray-Traced. The saved mode value tracks the session but is deliberately not restored at startup.

`[settings.ray_trace]` stores `live_taps = 8` (fixed anti-aliasing taps, snapped to 1, 4, 8 or 16) and `fire = true` (three dispersion chains). These controls appear under Ray-Traced View in the Render tab of the Advanced interface and reset with that tab. They do not change the Path-Traced sample target or denoise preference. Ray-Traced itself never denoises. Its banded spectral tint, approximate frost and omitted optical effects are described beside the controls.


## Preview Image and Output Renderers

`thumbnail_renderer` defaults to `"PathTraced"`; choose `"RayTraced"` through **Preview Renderer** in the Render tab of the Advanced interface or the preview offer's Picture Quality block. Ray-Traced preview images use 8 fixed AA taps with Fire on. Changing this choice marks cached preview images outdated once; Regenerate and startup offers compare against the selected renderer. Quick (Ray-Traced) remains a local CPU draft and never counts as a current persistent preview image.

`thumbnail_backdrop` (`"Grey"` by default; `"White"` or `"Black"`) is the tray library preview images are rendered on, independent of the live view's `backdrop`. It is part of the preview fingerprint (`backdrop=grey`), so changing it marks cached preview images outdated once. Set through **Preview Backdrop** in the Render tab of the Advanced interface or the preview offer's Picture Quality block. `"AsLit"`, a value of `backdrop`, is not offered here: the file is read as `"Grey"` and the notice names the key.

The still export and tilt-video dialogs each remember their own `engine` alongside their other output settings. Both default to Path-Traced; switching to Ray-Traced exposes Anti-Aliasing (1, 4, 8 or 16 taps, initially 16) and Fire. This choice is independent of the live view and preview renderer. Output jobs freeze the engine and its AA/Fire settings: Path-Traced jobs with no shadow and no reflection use format 1 and Ray-Traced jobs use format 2; the shadow alone makes a job use format 3, and any job with "Tray Reflection" above 0 uses format 4, with or without the shadow (a stone with color zones makes a Path-Traced job format 5, a turned HDR map format 6, an off-center stone (`camera_pan` not `[0.0, 0.0]`) format 7, a posed stone format 8, a scene with effects, a camera roll, concave tools, frosted planes or material emitters, or a tilt video over several axes at least format 9, and a Ray-Traced job with color zones format 10; the highest rule that applies wins, and the full ladder is in Chapter 23 of the manual). A job file's format is separate from the protocol: the format says which readers may open the file, the protocol says which peers may talk to each other, and workers and the app must use the same protocol (see [remote-rendering.md](remote-rendering.md)). The compute choices **Local Only**, **Remote Only** and **Local + Remote** work for both renderers. Ray-Traced output never denoises or adds optical overlays; metric-curve annotations on tilt videos still use the independent analytical tracer.
