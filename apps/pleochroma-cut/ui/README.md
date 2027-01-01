# UI structure

`app.slint` declares `MainWindow` and wires up the top-level layout (tabs,
menu bar, keyboard shortcuts, dialog overlays). It owns only window-level
state that has nowhere more specific to live: the design name in the title, the
open place (`active_tab`, `edit_view_entered`), File > Open Recent, the close
question (`close_confirm_open` and what stands beside it), the newest message
(`toast_*`, see "Messages") and `open_user_manual`. The declarations at the top
of `MainWindow` are the list.

Everything else -- every property and callback a dialog or panel needs -- is
declared on a per-feature `export global`. Most live in `ui/models/*.slint`;
the table names the file of each. A global that only one component folder uses
is not listed.

A global is instantiated once per top-level window. The windows are:
`MainWindow`, `CompareWindow`, `PathsWindow`, `MaterialReferenceWindow`,
`RoughPlannerWindow`, `LocateWindow`, `RigWindow`, `RoughColourWindow`,
`ColorPatternWindow`, `HelpWindow`. Rust reaches each window's instance through
that window's own handle. So a callback of a global that a second window uses
needs its own registration on that window, and a row in `WIRING`
(`tests/ui_static/windows.rs`); `every_window_answers_the_callbacks_it_calls`
fails without it.

| Global | File | Owns |
| --- | --- | --- |
| `ActivityModel` | `models/activity.slint` | The one list of running long actions (auto-solve, Deep Solve, Optimize, exports, ...) |
| `BatchModel` | `models/batch.slint` | Preview-batch and tilt-batch dialogs |
| `BodyColorEditorModel` | `models/body_color_editor.slint` | The material editor's path-aware L*C*h body-color editor: Tone, Chroma and Hue, the solved swatches at the reference paths, and the apply request (one undoable edit). Rust: `gui::editor::render_color`; the color maths is `pleochroma_editor::lch_color` |
| `BuildDesignModel` | `models/build_design.slint` | "Build this design": starts the generated rebuild lesson for a library design (the library list's menu, the detail header's More Actions menu, the palette) and says whether one is being prepared. Rust: `gui::editor::guide::build_design` |
| `CommandPaletteModel` | `models/command_palette.slint` | The command palette: open state, query and highlighted row live in Slint; Rust (`gui::commands`) fills the rows and runs the chosen command |
| `CompareModel` | `models/compare.slint` | The visual before/after compare window, and the comparison pane embedded in the Retarget dialog (separate instances per window) |
| `CuttingModeModel` | `models/cutting_mode.slint` | Cutting mode, the full-window one-step-per-page cutting screen (Edit > Cutting Mode..., the Cut Mode button, the palette). Rust: `gui::editor::cutting_mode` |
| `CuttingTableModel` | `models/cutting_table.slint` | The Cutting Instructions list: the keyboard cursor, the counts behind the filter, the index chips, copying the table or one step, and opening a step's tier. It also draws the index wheel (`wheel_of`). The cursor is `step_row`, the filter uses `count_rows` and `row_shown`, and the chips use `split_indices`, `shown_as_text` and `chip_columns`. The actions are `copy_rows`, `copy_row_of` and `open_tier`. Rust: `gui::library::detail::row_cursor`, `gui::library::clipboard` |
| `MessageModel` | `models/messages.slint` | Each window's message stack and the newest message's text, kind and visibility. Filled by `gui::messages` |
| `MaterialRulesModel` | `models/material_rules.slint` | The material editor's preset templates, optics check, Save reasons and confirmation texts, shared with the browser. Rust: `gui::optics::custom_materials::rules` |
| `MenuText` | `models/menu_text.slint` | The titles of the menu bar, with `&` doubled where the system draws the menu. Rust: `gui::menu_text` |
| `CommandModel` | `models/commands.slint` | The desktop's command table as Slint asks it: `can(id)`, `why_not(id)` and `run(id)`. Rust: `gui::commands::model` |
| `DesignSettingsModel` | `models/design_settings.slint` | Pure callbacks for the "Some advanced settings are in use" lines of the Design settings panel, the Preform tab and the Stone tab (`advanced_in_use`, `preform_in_use`, `index_override_in_use`): whether a control the Simple interface hides holds a non-default value. Rust: `gui::editor::design_settings_model` |
| `DesignLightingModel` | `models/design_lighting.slint` | The Lighting tab's "Lighting for this design" group: whether a design can remember its lighting in the library database and the two buttons for it. Rust: `gui::render::design_lighting` |
| `DispersionEditorModel` | `models/dispersion_editor.slint` | The material editor's Dispersion section: a custom material's index curve typed as Sellmeier or Cauchy coefficients. Rust: `gui::optics::dispersion_editor` |
| `EditorModel` | `models/editor.slint` | The Design place's editor: tiers, solve, optimize, deep solve, new-design/gear-remap dialogs |
| `EscapeLadder` | `models/escape_ladder.slint` | The order in which Escape goes back on the Design place (what lies over the picture, then the tier selection), asked by the picture, the tier table and the window's shortcuts |
| `ExportModel` | `models/export.slint` | The render-export dialog, including its "Transfer" choice |
| `ExportRunModel` | `models/export_run.slint` | "Is an export running?" (the still export, the tilt video or a queue job; every Start control is disabled while it is true) and the text of the header's export indicator (`components/export_chip.slint`), which shows a dialog export that runs in the background and reopens its popup. Rust: `gui::export_run` |
| `GuideModel` | `models/guide.slint` | The worked-example guide panel: steps, navigation, control locks |
| `HelpModel`, `HelpTopics` | `models/help.slint` | The in-app help: the manual's blocks and chapter list, search, Back/Forward, the glossary dialog. `HelpTopics` holds the topic ids a `HelpButton { topic: ...; }` opens (a Rust test keeps them equal to `gui::help::topics`). A global is per window, so the help window (`components/help_window.slint`) has its own instance, filled by `gui::help` |
| `HoverHint` | `models/hover_hint.slint` | The line under the command bar: what the button under the pointer does, with one owner at a time |
| `HistoryModel` | `models/history.slint` | The Inspector's History tab: the undo history as rows (newest first, ending with "Start"), the row pictures (a pure `thumbnail` callback answered from a cache and drawn on a worker thread), and the `jump` to a step. Filled by `gui::editor::history_panel` |
| `VariantsModel` | `models/variants.slint` | The History tab's Variants view: the open design's saved variants (rows with pictures, newest first), the compare boxes, the save/rename/note/delete form, and the text comparison page. Variants live in the library database by design id. Filled by `gui::editor::variants` |
| `LibraryModel` | `models/library.slint` | The catalogue/diagram list, filters, metadata editor |
| `ManipulateModel` | `models/manipulate.slint` | The Solid viewport's angle/depth/index drag handles, their hint line, the Snap pill and the Slice tool (mode, rubber-band line, provisional tier buttons) |
| `OpticalModel` | `models/optical.slint` | The optical diagnostics overlay state (separate from the beauty accumulation): which maps are on, opacity, and the still and video options |
| `OptimizeModel` | `models/optimize.slint` | The Inspector's Optimize tab: objective preset, what may change, angle ranges, run settings and the ranked candidates. Rust: `gui::editor::optimize_panel` |
| `ParametersModel` | `models/parameters.slint` | The Design panel's own state: open or folded to its rail, and the open tab (Tiers, Stone, Lighting, Render). Rust: `gui::parameters_dock` |
| `PathBuilderModel` | `models/path_builder.slint` | The manual Design Paths builder: the selected command, index sets, Meet At and merge choices, inputs and preview status. Updates rebuild the ghost, Apply cuts the stone in one Undo step, and Cancel closes the builder. |
| `PhysicscolorModel` | `models/physics_color.slint` | The material editor's physics color mode (UI shown only in builds with the `physical-color` feature). Rust: `gui::optics::physics_ui` |
| `PreformDrawingModel` | `models/preform_drawing.slint` | The short labels of the Preform tab's drawing. Rust: `gui::editor::view` |
| `PreferencesModel` | `models/preferences.slint` | App-wide preferences: the Simple/Advanced switch (`simple_mode`, read by other components to hide advanced controls), UI scale, high contrast, larger handles, the welcome-tour flag and the Preferences dialog's open state |
| `RawTextModel` | `models/raw_text.slint` | The Edit as Text dialog: the cutting instructions as `.asc` text, a live check, a summary of what applying would change, and a line comparison. Rust: `gui::editor::raw_text` |
| `RayTracedNote` | `models/ray_traced_note.slint` | What the Ray-Traced renderer leaves out, in a short and a full sentence for the picture, Compare and Export |
| `RecentDesignsModel` | `models/recent_designs.slint` | The rows of the start card "Open Recent": at most four files, each with name and folder. Rust: `gui::recent_designs` |
| `RelationModel` | `models/relation.slint` | Tier relations (a tier's angle follows other tiers): "Remove relation", the hint for an angle cell that cannot be edited, and the Steps panel's "Keep linked" Generate. The relation itself is typed into the Tier form's Angle field with a leading `=` |
| `RemoteWorkerModel` | `models/remote_worker.slint` | The one remote endpoint ("Remote Coordinator" form), "served by", library switch and mirroring |
| `RenderJobsModel` | `models/render_jobs.slint` | The render queue: the Jobs window (File > Render Jobs...), the header's Jobs chip and the Add to Queue buttons. Rust: `gui::render_jobs` |
| `RetargetModel` | `models/retarget.slint` | The "Retarget for material" dialog |
| `RoughPlanModel` | `models/rough_plan.slint` | The Rough Planner window (Library > Plan Rough...): inputs, results, saved plans |
| `RoughUi` | `components/rough_planner/state.slint` | What is open in the Rough Planner: menus, folds, the plan being renamed or deleted |
| `DesignSheetModel` | `models/design_sheet.slint` | The Design sheet: whether it is open and where the Design row stands in the window |
| `SettingsModel` | `models/settings.slint` | The render-quality settings: Live Compute, Local Compute, preview size and the other controls of the Render tab |
| `ShaderCacheModel` | `models/shader_cache.slint` | The startup build of the GPU shader cache: the card at the bottom right with a bar for Ray-Traced and Path-Traced, and its Hide. Rust: `bridge::shader_cache` |
| `ShortcutsModel` | `models/shortcuts.slint` | The keyboard-shortcuts overlay |
| `SliderModel` | `models/sliders.slint` | The sliders beside the Tier form's Angle field and the Preform tab's number fields; ranges, steps and presets come from Rust through pure callbacks |
| `SolidPreviewModel` | `models/solid_preview.slint` | The Design place's viewport (`SolidViewportView`): view mode, camera and overlays |
| `SweepModel` | `models/sweep.slint` | The Angle Sweep dialog (Edit > Angle Sweep...): the form, the run's progress, and the table, chart and readout of the finished sweep; the dialog is `components/sweep_dialog.slint` |
| `TemplateGalleryModel` | `models/templates.slint` | The New Design dialog's template gallery |
| `Theme` | `crates/pleochroma-ui-kit/ui/theme.slint` (re-exported by the stub `theme.slint`) | The color palette and other design tokens. Read from `.slint`; exported to Rust only for its `high-contrast` flag, which every color token switches on (Rust sets it per window: `gui::preferences`). Use `Theme` tokens, never hex literals, so the high-contrast palette reaches new code (see "Colors and high contrast" below) |
| `TierCommit` | `models/tier_commit.slint` | The Tier form's commit: whether the draft differs, whether it may be saved, the save and "Discard", also while the inspector is not on screen |
| `TypedDrafts` | `models/typed_drafts.slint` | Text typed into a field and not entered yet, kept by id until Enter or until an action applies it. Rust: `gui::editor::callbacks::tier_actions::typed_drafts` |
| `TierTableModel` | `models/tier_table.slint` | The few callbacks the tier table and the Tier form need from Rust beyond `EditorModel`'s edits: the multi-select Offset box, the "+ Add" facet box and the Rotate buttons read what was typed as a number or a small calculation (`eval_number`) and say in a toast when they cannot; `explain_concave_angle` answers F2 on a concave tier. Rust: `gui::editor::tier_table_model` |
| `TiltModel`, `TiltVideoExportModel`, `TiltOverlayModel` | `models/tilt.slint` | Tilt performance graphs, the added curves of the tilt dialog and the tilt-video export section |
| `TiltWindows` | `models/tilt_windows.slint` | The words for the range of the tilt figures: the range on display (Preferences, Tilt Average Range) and the one the scoring tools average over. Rust: `gui::preferences` |
| `TutorialsModel` | `models/tutorials.slint` | The tutorial browser (Help > Tutorials...), the welcome dialog and the empty state's library hint. Rust: `gui::editor::guide::browser` |
| `UpdateModel` | `models/update.slint` | The new-version check: the one-time question, the Preferences switch and Check Now, and the notice under the header. Rust: `gui::update_check` |
| `UndoRedoLabels` | `components/editor_command_bar/edit_groups.slint` (re-exported by `components/editor_command_bar.slint`) | The Undo/Redo wording shown by the command bar and the Edit menu (declared beside the Undo/Redo group because both import it from there) |
| `VerdictModel` | `models/verdict.slint` | The overall Good / Check / Problem verdict of the open design: the word, the headline sentence, the reasons (each with a Show tier and an optional Fix), the stale and busy flags, and the `fix_reason` callback. Shown by `components/verdict_badge.slint` and `components/verdict_popover.slint` in the status strip. Rust: `gui::editor::verdict` over `pleochroma_editor::verdict` |
| `ViewportModel` | `models/viewport.slint` | The 3D gem viewport's camera/lighting/material controls |
| `Zoning` | `models/zoning.slint` | Rough color and color zoning, always on. Planner window instance: the "Rough Color..." button, whether the shown plan has a stored color (`colour_available`), why a stored color is not shown (`colour_problem`), the "Stone Orientation" choice and "Use Color" on a design row. Main window instance: the stone's own color pattern and the typical patterns of its species (Stone tab, Color popup), and the Color Pattern section of the material editor. Rust: `gui::rough_colour`, `gui::rough_plan::zoning_hooks` |
| `BaselineModel` | `models/baseline.slint` | The Baseline and the change of each figure since it. Rust: `gui::editor::baseline` |
| `TierDraft` | `models/tier_draft.slint` | What is typed in the Tier form, kept while the inspector is not mounted |
| `FlatDraft`, `ConcaveDraft` | `models/concave_draft.slint` | The pure helpers that seed and compare that draft for a flat and a concave tier |
| `TrialsModel` | `models/trials.slint` | The Trials view. Rust: `gui::editor::trials` |
| `TuneModel` | `models/tune.slint` | The Tune view. Rust: `gui::editor::tune_panel` |
| `PathsModel` | `models/paths.slint` | Design Paths, in the inspector and in its own window (two instances). Rust: `gui::editor::explore` |
| `SurfaceModel` | `models/surface.slint` | Facet finish. Rust: `gui::editor::callbacks::tier_actions::surface`, `gui::editor::manipulate::surface_overlay` |
| `FacetingMachineModel` | `models/faceting_machine.slint` | The Faceting Machine preference. Rust: `gui::render::faceting_machine_ui` |
| `CrystalAxisModel` | `models/crystal_axis.slint` | The crystal axis of the open design and its overlay. Rust: `gui::render::crystal_axis_ui`, `gui::editor::manipulate::crystal_axis_overlay` |
| `RenderEffectsModel` | `models/render_effects.slint` | Inclusions and other effects of this stone. Rust: `gui::render::inclusion_effects`, `gui::render::physics_effects_ui` |
| `RiRangeModel` | `models/ri_range.slint` | The refractive-index range chip. Rust: `gui::editor::ri_range` |
| `RiFieldModel` | `models/ri_field.slint` | The range field of the Design settings and the wait for it at export. Rust: `gui::editor::ri_range` |
| `RiChartModel` | `models/ri_chart.slint` | The RI chart. Rust: `gui::editor::ri_chart` |
| `RiBatchModel` | `models/ri_batch.slint` | The library batch that computes RI ranges. Rust: `gui::batch::ri_range` |
| `ColorPatternModel` | `models/color_pattern.slint` | The Color Pattern window's own instance. Rust: `gui::color_pattern` |
| `PatternUi` | `components/color_pattern/state.slint` | What the Color Pattern window alone knows; Rust only resets it |
| `ColorVariantsModel` | `models/color_variants.slint` | The material editor's color variants. Rust: `gui::optics::color_variants_section` |
| `CrystalAxisEditorModel` | `components/material_editor/crystal_axis_row.slint` | The material editor's crystal axis row, filled with the dialog and read at Save. Rust: `gui::optics::custom_materials` |
| `AxisCurvesModel` | `components/material_editor/axis_curves.slint` | The material editor's curves per axis, filled with the dialog and read at Save. Rust: `gui::optics::custom_materials` |
| `InclusionFamiliesModel` | `components/material_editor/inclusion_families.slint` | The material editor's inclusion families, filled with the dialog and read at Save. Rust: `gui::optics::custom_materials` |
| `StructureParamsModel` | `components/material_editor/structure_params.slint` | The material editor's structure parameters, filled with the dialog and read at Save. Rust: `gui::optics::custom_materials` |
| `MaterialReferenceModel` | `models/material_reference.slint` | The Material Reference window. Rust: `gui::material_reference` |
| `JobEditModel` | `models/job_edit.slint` | The Edit Render Job dialog. Rust: `gui::render_jobs::edit` |
| `JobCopyModel` | `models/job_copy.slint` | The Copy to Materials dialog. Rust: `gui::render_jobs::edit` |
| `LibrarySessionModel` | `models/library_session.slint` | The banner of a start that could not open the library. Rust: `gui::main_window` |
| `SettingsRecoveryModel` | `models/settings_recovery.slint` | The banner of a start that found the settings damaged. Rust: `gui::main_window` |
| `RadvWorkaroundModel` | `models/radv_workaround.slint` | The RADV shader workaround: its question, switch and restart. Rust: `gui::radv_workaround` |
| `LibraryBatchModel` | `models/library_batch.slint` | The status strip's chip for a library batch whose dialog is hidden. Rust: `gui::batch` |
| `LongJobModel` | `models/long_jobs.slint` | The counter that moves when a long job starts or ends. Rust: `gui::long_jobs` |
| `ControlRules` | `models/control_rules.slint` | Layout arithmetic of shared controls |
| `PopupPlace` | `crates/pleochroma-ui-kit/ui/components/kit/popup_place.slint` (re-exported by the stub `models/popup_place.slint`) | Where a popup menu opens |
| `ProblemBannerState` | `components/solid_viewport/problem_banner.slint` | Whether the picture's problem banner is shown, and what it says |
| `ShowState` | `components/solid_viewport/show_menu.slint` | The overlay toggles of the design picture |
| `GestureCardSize` | `components/gem_viewport/gestures.slint` | How tall the card of gestures is |
| `ScrollKeys` | `components/scroll_keys.slint` | Which keys scroll a page or a list, and where to |
| `AdvancedNoteText` | `components/advanced_note.slint` | The sentence of the line that says advanced settings are in use |
| `CanvasInk` | `components/locate/photo_canvas.slint` | The colors of the paths drawn over a photo |
| `RetargetInk` | `components/retarget_dialog/parts.slint` | The colors of the words in the lists of the Retarget dialog |
| `KeyboardModel` | `crates/pleochroma-ui-kit/ui/components/kit/keyboard.slint` | What holds the keyboard in this window, and the comparison of shortcut letters. Rust: `gui::keyboard_home` |

A `.slint` component reads/writes a global directly (`EditorModel.solve()`,
`LibraryModel.search_text`), the same way it would read `root.` on a
window-level property -- no forwarding through `MainWindow` is needed. On the
Rust side, reach a global through the `MainWindow` handle: `ui.global::<EditorModel>().on_solve(...)`,
`ui.global::<LibraryModel>().set_search_text(...)`. `global()` comes from
`slint::ComponentHandle`, so any file that calls it needs `use slint::ComponentHandle;`
in scope.

`in` is written by Rust, `in-out` also by a component, `out` is worked out in the global.
The rules in `tests/rules/unread_properties.rs` find an `in-out` that no component writes
(`needless_in_out`), a property nobody reads (`unread_property`), a callback nobody calls
(`uncalled_callback`) and a row field nobody reads (`unread_row_field`).

## Messages

- Use `gui::show_toast(ui, text, kind)` for a main-window action or a background result. It follows the last focused open window and falls back to the main window.
- Use `messages::tell_in(&host.window, text, kind)` for an answer to a press in a secondary window.
- If the answer outlives its window, use `messages::tell_in(main, text, kind)`. Bring the main window forward only when the action itself leads there.
- Use `LiveText` in the form for a lasting state, such as a problem with a typed value or a plan that is still running.

Every window owns its `MessageModel`. Let the message board update it. Use a `MessageKind` for the outcome. Warnings and errors wait for dismissal, and information and success cards expire 3.5 seconds after they appear.

## Colors and high contrast

Fixed-width text uses `Theme.font-mono`, never a font name.

Every color in a `.slint` file comes from a `Theme` token (`theme.slint`); no hex
literal, no `white`/`black`. `Theme` (`crates/pleochroma-ui-kit/ui/theme.slint`) names
the tokens and forwards to `PleoPalette` in `crates/pleochroma-ui-kit/ui/shared/palette.slint`.
There each token is `root.high-contrast ? <hc> : <normal>`, so the one Preferences switch
recolors the whole UI. A new token needs a line in both files. When a role has no token,
add one whose normal value is the literal you would have written (the normal look must not
move) and whose high-contrast value meets the ratios in `theme.slint`'s header.

Roles that already have a token, besides the general surface, border and text ones:

| Role | Tokens |
| --- | --- |
| Chip or field rows, unselected pill | `surface-chip`, `surface-chip-off` |
| Selected series pill (20 % tint) | `tint-cyan`, `tint-amber`, `tint-red`, `tint-purple`, `tint-neutral` |
| Tilt graph and its dialog | `surface-graph`, `surface-graph-popup`, `chart-bg`, `chart-border`, `chart-grid`, `chart-grid-mid`, `chart-guide`, `chart-crosshair`, `chart-extinction` |
| Orange attention banner | `notice-surface`, `notice-accent`, `notice-accent-hover`, `notice-text` (ink on the accent: `text-on-accent`) |
| Library badges | `badge-amber-bg`, `badge-emerald-bg`, `badge-purple-bg`, `badge-orange-bg`, `badge-orange-text` |
| Overlays on the Design picture | `viewport-bg`, `hud-surface`, `hint-surface`, `hint-text`, `scrim-light`, `picture-mark`, `picture-mark-shadow` |
| Shadows | `modal-shadow`, `toast-shadow`, `shadow-heavy`, `shadow-medium` |
| Switch knob | `toggle-knob` (black in high contrast, so it shows on the light off-track and on every accent track) |
| Logo mark, Compare legend | `brand-mark-bg`, `compare-removed`, `compare-added` |

Data colors (a chart series, a swatch that shows a real gem or material color, the
Compare overlay's red and green) are the same in both palettes: the token exists to name
the role, and the surfaces and labels around it are what change.

Color maths on a token is fine (`Theme.accent-amber.with-alpha(0.14)`); on a literal it
is not. Rust-side rasters that bake a theme color into pixels (the Compare and Rough
Planner pictures) keep the normal value on purpose; their comments say why.

The standard widgets (`Button`, `LineEdit`, `ComboBox`, `Slider`, ...) draw from Slint's
style palette, not from `Theme`. The app is dark only, so they are dark in both palettes.
Two things pin that: `build.rs` compiles the UI with the `fluent-dark` style (the compiler
then fixes the color scheme to dark for every window from the first frame), and the
`changed high-contrast-watch` block in `theme.slint` sets `Palette.color-scheme` to dark again
whenever the switch flips (a `changed` block does not run at start-up, which is why the
style is the main pin). That block lives in the global, so every window that has a `Theme`
is covered. The style's own control borders stay subtle in high contrast; a custom control
draws its own border from the tokens.

## `changed` persistence hooks

A few properties persist their value to `AppSettings` on every edit. That
wiring is two matched halves:

- The global itself declares a `changed` block that turns the property edit
  into a callback invocation, e.g. `models/editor.slint`'s
  `changed auto_solve_budget_ms => { auto_solve_budget_ms_changed(auto_solve_budget_ms); }`.
  This lives on the global that owns the property, not on `MainWindow`.
- Rust registers a handler for that callback (`gui::main_window::callbacks`, or the
  module of the feature) that writes the new value into `AppSettings` through the debounced
  `SettingsPersister`.

`SolidPreviewModel.view_mode_changed` and `EditorModel.auto_solve_budget_ms_changed`
have this shape. (The view mode is saved this way but not restored:
`gui::startup_settings` always starts the viewport in Solid mode.) Two things look
like it and are not: `LibraryModel.panel_collapsed_changed` is called by hand where
the cutter folds the list (`components/diagram_list.slint`), because a fold for lack
of width must not be saved; and a `changed` block that only starts work inside Slint,
such as `changed is_open` in `models/export.slint`, saves nothing.

## Lists and their rows

- Pass a row's id to its callback, as in `open_saved(int id)`. Rust looks up
  the id in its own data. If the row has gone, close its menu or question and
  tell the user why when they pressed an action.
- Store which row has an open menu, rename field, delete question, selection or
  keyboard cursor by id. Use properties such as `menu_id`, `rename_id`,
  `delete_id` and `selected_id`, with `-1` for none. Write the result of
  `kept_id(..)` back after each sync.
- Keep this state in a global or in the window so it survives a component's
  removal by an `if`.
- Compute `selected_index` when a control such as a `ComboBox` needs it. A
  printed row number such as `order_idx` or "Step 5" is a display value.

```slint
for row in Model.rows: Card { open: root.menu_id == row.id; }
```

Rust changes a list in place (`gui::model_sync`, from `pleochroma-ui-kit`), so `changed rows => {..}`
does not run when a row comes, goes or changes. Do the work in Rust, or keep the
handler for another list object and watch the count beside it, using
`property <int> row_count: root.rows.length;` and `changed row_count => {..}`.

A one-way `value: row.value` ends with the first write of the control. See the
field contract.

A `pure callback` that takes a list reads it with `model_sync::tracked_rows`.

## Tooltips, keyboard reach and screen readers

A control is built from a shared piece that already has a tooltip, a focus ring, Tab, Space
and Enter, and a screen-reader label. Pass it a `hint`: one plain sentence saying what it does.
Why it is grayed out goes into `reason`, one plain sentence with its full stop: it is shown
instead of the hint while `enabled` is false (`reason: CommandModel.why_not(id)` for a command).
Leave `hint` alone and never build "grayed out because" into it. An empty hint shows no tooltip.

- Shared controls, each with `hint`, `reason` and `enabled`: `PillButton`, `ModePill` and
  `SegmentPill` (`pill_button.slint`), `IconButton` (`icon_button.slint`), `ChipToggle` and
  `ActionButton` (`chip_toggle.slint`), `CompactButton`, `CompactIcon` and `TipButton`
  (`compact_controls.slint`), `HelpToolButton` (`help_button.slint`, switched by `active`), and
  `KitButton`, `KitIconButton`, `KitSegment` and `KitMenuItem` of the kit.
- `SearchBox` (`search_box.slint`) for a search field with its clear button.
- The standard widgets (`LineEdit`, `ComboBox`, `SpinBox`, `Slider`) have no tooltip of their
  own and a screen reader does not take the caption beside them as their name. For a value,
  take `TypedField` or one of the `Follow` controls first (see "Fields and controls that edit a
  value"); they carry `hint` and `reason`. Wrap what is left in `TipBox { hint: "..."; }`
  (`tip_box.slint`; it has `reason` too) and give it an `accessible-label`. `FieldCaption` in
  the same file is a caption with a tooltip.
- When the look is special, build the control on `KitPress`
  (`@pleochroma-kit/components/kit/press.slint`) instead of a `FocusScope`, a `TouchArea` and a
  `Tooltip` of its own. Put it last; it fills the control. `takes_click` is off by default, so a
  click leaves the keyboard where it is; turn it on for a choice in a group, a tab or a list row.
  `opens` lets Down press a button with a menu, `grab` takes the keyboard when it is created,
  `reachable` decides whether Tab stops here. The control draws its ring from `held`:

```slint
export component XButton inherits Rectangle {
    in property <string> text; in property <string> hint; in property <string> reason; in property <bool> enabled: true;
    callback clicked();
    border-width: press.held ? 2px : 0px; border-color: Theme.accent-cyan-hover;
    accessible-role: button; accessible-label: root.text; accessible-description: press.said; accessible-enabled: root.enabled;
    accessible-action-default => { if root.enabled { root.clicked(); } }
    /* drawing */
    press := KitPress { enabled: root.enabled; hint: root.hint; reason: root.reason; pressed => { root.clicked(); } }
}
```

- A name typed in place (rename, new tag) is an `InlineEdit`
  (`@pleochroma-kit/components/kit/inline_edit.slint`):
  `InlineEdit { initial: name; label: "New Name"; committed(text) => { .. } cancelled => { .. } }`.
  It takes the keyboard and selects all when it appears, Enter and leaving the field commit once,
  Escape cancels. The host removes it in both callbacks, and focuses the opener when
  `has_focus` is true there. `draft` is the text typed so far, for a field in a row that can
  be built again. A name form with its own Save and Cancel is a dialog field instead.
- Names start with the visible text. `accessible-checked` needs `accessible-checkable: true`.
  The role sits on an element that contains the focus scope. A layout may carry `accessible-*`
  properties (only `x` and `y` of a child cannot be set in it); the texts inside a labeled row
  get `accessible-role: none`.
- The rules target (`tests/rules/controls.rs`) holds these: `CHECKED_WITHOUT_CHECKABLE`,
  `CONTROL_WITHOUT_HINT`, `WIDGET_WITHOUT_HINT`, `WIDGET_WITHOUT_NAME`, `MOUSE_ONLY`,
  `NO_RING` and `RING_COLOR`. The breaches that are left stand by file in
  `tests/rules/known/<rule>.tsv`; a list only shrinks.
- Where the keyboard is (`@pleochroma-kit/components/kit/keyboard.slint` and `components/kit/modal.slint`).
  Slint forgets the keyboard when the focused control is removed or hidden, so every window
  has one place that holds it and one that gives it back:
  - A `KeyboardSurface` is the base scope of a window (layer 0) and of a full-window layer.
    One `KeyboardWatch { at_rest: <base scope>.has-focus; }` per window hands a lost keyboard
    to the topmost surface within 100 ms. Never add a `changed` handler that only focuses a
    scope to rescue the keyboard.
  - A dialog's root is a `ModalScope`, a surface that draws the backdrop, takes the keyboard
    on opening, keeps Tab and Shift+Tab inside, takes Escape (`dismissed`) and Enter
    (`confirmed`, when `can_confirm`) and passes any other key to `other_key`. Never set
    `key-pressed` or `capture-key-pressed` on it. A field that wants the keyboard takes it in
    its own `init`, with `focus_on_open: false` on the dialog. Enter that means something else
    in a field calls `KeyboardModel.take_enter()` in `accepted`.
  - A `Shield` is the first child of every card or panel that lies over something: no click
    and no wheel passes it.
  - Layers: a dialog's `layer` equals the `z` of its mount; a question inside a dialog keeps
    the default layer of `ConfirmActionDialog`, above every dialog.
  - Compare a letter of a shortcut with `KeyboardModel.chord(event, "s", shift)`, which is
    right with Caps Lock on. Ask `KeyboardModel.typing()` whether a text field has the
    keyboard, in a handler and never in a binding. A new text field needs nothing for the
    keyboard.
- The one exception is a full-screen layer that must not let any key reach the design
  underneath (Cutting Mode): it keeps its own Tab and Shift+Tab cycle on a `KeyboardSurface`
  over its enabled controls (`CuttingModeModel.focus_index`, the slots are described at
  `slot_of`), Enter or Space presses the one it rests on, and the screen draws the ring
  itself (`CmButton.focused`).
- Context help: `HelpButton { topic: HelpTopics.some-topic; }` in the dialog's header. The topic
  is listed in `models/help.slint` and in `gui::help::topics`; a Rust test keeps them equal. A
  separate window has its own `HelpModel`: the function that creates the window calls
  `help::wire_help_buttons`, which forwards its `open_topic` to the main window.
- Simple mode: hide with `if GuideModel.shows_advanced()`, and show `AdvancedNote` when a
  hidden value is off its default. The "in use" decision is a pure Rust function with tests,
  reached through a pure callback on the dialog's global (`ExportModel.advanced_in_use`,
  `RemoteWorkerModel.advanced_in_use`, `RetargetModel.advanced_in_use`).
  The contract of the note: a Slint struct with the values Simple hides, one pure callback
  `<X>_in_use(TheStruct)` on the surface's own global, and a Rust struct `Hidden...` with
  `const DEFAULT` and `in_use`; a test ties `DEFAULT` to the stored default and has one line per
  value. The Slint side is one line (`!GuideModel.shows_advanced() && XModel.advanced_in_use(..)`),
  with no literal and no `!=` (the rules test `advanced_notes`). A value the cutter can set in
  Simple does not count as advanced.
- Commands: whatever is a command of `gui::commands` asks `CommandModel`
  (`models/commands.slint`). `CommandModel.can(id)` goes into `enabled`, `why_not(id)` into a
  button's `reason`, and a menu item or key calls `run(id)`, which says why when the command
  cannot run. Do not write a second `enabled` expression, and do not ask the model inside a
  property a command's facts read. A new command is one table entry, with a row in
  `OPENS_A_DIALOG` (`gui::commands::registry`) when it opens a dialog.

## Fields and controls that edit a value

In Slint a one-way binding (`text: Model.x;`, `current-index: Model.i;`, `checked: Model.b;`,
`value: Model.v;`) ends at the first keystroke, pick or drag. After that the control never shows
the model again. A click on a button does not take the keyboard from a field, and a field that
is removed never runs its `changed has-focus`. So decide first who owns the text. There are
three kinds of field.

1. A design field (main window; one entry is one edit of the design, the look or a trial) is a
   `TypedField` (`components/typed_field.slint`) with a draft id. It applies on Enter, on
   leaving, when it goes away and before every action. `TypedText` in the same file is the
   field of several lines: Enter is a new line there, and leaving applies. Both work in the
   main window only.

```slint
TypedField {
    draft_id: "stone-width";
    saved: EditorModel.design_girdle_diameter_text;
    label: "Girdle Width in Millimeters"; hint: "..."; placeholder: "not set"; enabled: root.unlocked;
}
```

2. A dialog field (Export, New Design, Retarget, Sweep, the material editor) is read by Start or
   Save. The model owns the text: `LineEdit { text <=> ExportModel.filename_template; }`. A chip,
   a slider and Rust write the same property, and Rust reads it when the action runs and answers
   with a sentence. No commit and no draft, and never only a number beside the field.
3. A field of a session window (planner, color wizard, pattern editor, rig, locate) is two-way on
   the window's model, as `RoughField` is. The window has one function,
   `settle_typed(host: &Rc<Host>) -> Result<(), String>`, that compares every typed text with the
   session, applies what differs and returns the first refusal. Every action of the window starts
   with it, and every change of the session pushes the texts again.

When the property is a plain `in-out` of the model and nothing refuses it, use `<=>` on the
standard widget: `checked <=> Model.x; toggled => { Model.edited(); }`. When the value comes from
a model row, is computed or can be refused, use a control of `components/follow_controls.slint`:

- `FollowCombo { options; index; label; hint; picked(i) => {} }` (`-1` stays "nothing picked")
- `FollowCheck { text; checked; hint; toggled(on) => {} }`
- `FollowSpin { value; minimum; maximum; step; label; hint; edited(v) => {} }`
- `FollowField { value; label; hint; edited(text) => {} committed(text) => {} }` for a text field
  in a model row; `committed` comes once for an entry, on Enter or on leaving.

The owner writes the model inside the callback: when it returns, the control shows the model,
also after a refusal. The owner of a `FollowField` writes the typed text into its row unchanged,
so that a later reset to the old value is seen.

A `ValueSlider` follows by itself (`value` in, `moved(v)` out); a standard `Slider` only with
`value <=>`. `moved` is the preview and `released` the one edit. A slider beside a `TypedField`
calls `field.set_text(..)` in `moved` and `field.commit()` in `released`.

An untouched text is never written back. A text that cannot be read stays, is marked and is
named. A decimal comma is read as a point, and only a text that mixes comma and point is
refused. The rules test `field_bindings` holds the binding rule; what is left stands in
`tests/rules/known/one_way_binding.tsv`, and that list only shrinks.

## Adding a dialog or panel

1. Pick the global that owns the feature (or add a new `export global` in
   `ui/models/<feature>.slint` if none fits), and declare its properties and
   callbacks there -- not on `MainWindow`.
2. Import the global into the `.slint` file that hosts the dialog with
   `import { YourModel } from "models/your_model.slint";`, and list it with its
   row structs in `ui/exports.slint`, so generated Rust code (`crate::YourModel`)
   can name it.
3. Reference the global's properties/callbacks directly from the component
   tree (`YourModel.some_property`), rather than forwarding them through a
   chain of `in-out property`/`callback` pairs on intermediate components.
4. On the Rust side, register callback handlers and push property updates
   through `ui.global::<YourModel>()`, and add `use slint::ComponentHandle;`
   to any file that is new to calling `.global()`.
5. If a property needs to persist across restarts, add the `changed` block on
   the global itself (see above) and register the matching handler in
   `gui::main_window::callbacks`, or the module of the feature.
6. Give every control a tooltip and an accessible label (see "Tooltips, keyboard reach and
   screen readers"), put a `HelpButton` in the header, and decide what Simple mode hides.
   Every file is checked. A color that represents data gets an entry in `DATA_COLORS` with its reason.

7. Add a unit test of its keys and fields (see [Testing a component](#testing-a-component)).
8. A dialog's root is `ModalScope`. Its mount carries `z` and the same `layer`, and its flag
   gets an arm with the dialog's title in `WindowState.open_dialog`.

A `.slint` file has at most 800 lines (`tests/rules`, `FILE_LENGTH`). A component that grows keeps
its file; its sections become components in the folder of the same name (`parameters_panel/stone_tab.slint` and
`stone_tab/`). A section gets what it needs as `in` properties and reports through callbacks; what
only one section uses belongs to that section. Tests read a component with `app_source::parts`.

## Testing a component

1. **Decision.** Put the decision in a plain Rust function and test its cases in
   the module's `tests`.
2. **Component.** Test behavior written in Slint in a small window around the
   shipped component.
3. **Handler.** In the module's tests, build the app's window, call the one setup
   function under test, then invoke its callback and check the result.

To add a component unit:

1. In `test-support/ui-units/ui/<family>.slint`, declare a `<Component>Unit` that
   inherits `Window`, with a fixed size and `default-font-family: "FixedTestFont"`.
   Give the shipped component an ID and expose its inputs and callbacks through
   the unit. Extend the existing unit if the component already has one.
2. Export the unit and any globals it needs from `test-support/ui-units/ui/units.slint`.
3. Add a `#[test]` in `tests/ui_units/<family>.rs`. Use `on_ui_thread` in
   every test that builds a window.

These tests run without an event loop, so a worker's answer lands through a
function the test can call directly. See [the focus and key tests](../tests/ui_units/kit.rs)
and [the binding test](../tests/ui_units/fields.rs).

## The shared kit

`theme.slint` and `components/kit/{kit,icons,panel}.slint` live in the `crates/pleochroma-ui-kit`
crate (`ui/` at the same relative paths), so the coordinator and the Android app, and a packaged
crate, import them without reaching into this folder. The files at those paths here are stubs that
re-export items from `@pleochroma-kit/<same path>`. A stub exists only where a file of this folder
imports it; new code imports from `@pleochroma-kit/...`. The kit's `shared/` files have no stub: import them as `@pleochroma-kit/shared/<name>.slint`. `build.rs` registers the library with
`pleochroma_ui_kit::library_paths()`. Edit the kit's file, never the stub. Other kit files
(`components/kit/stone.slint`, `components/kit/r2r.slint`, `components/kit/r3c.slint`) stay here.
