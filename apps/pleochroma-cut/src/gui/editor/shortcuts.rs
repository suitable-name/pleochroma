//! The single source of truth for every keyboard shortcut this app's editor
//! implements. One Rust table feeds BOTH the in-app overlay
//! (`ui/components/shortcut_overlay.slint`, opened from Help > Keyboard
//! Shortcuts and from `?`) and a generated section of
//! `docs/manual/appendix-b-keyboard-shortcuts.md`, via [`render_markdown_section`]
//! and this module's own test comparing that output against the file's generated
//! block -- so the two cannot drift.
//!
//! Every [`SHORTCUTS`] row names keys that one of these handlers reads:
//!
//! - `global_shortcuts`, the `ShortcutScope` of `ui/components/app/shortcut_scope.slint`;
//! - `table_focus` (`ui/components/editor_tier_table.slint`);
//! - `viewport_focus` (`ui/components/solid_viewport.slint`);
//! - the `LineEdit` of `TierAngleCell`
//!   (`ui/components/editor_tier_table/tier_angle_cell.slint`);
//! - `handle_key` (`ui/models/cutting_mode.slint`).

/// One keyboard shortcut: the literal key combination, what it does, and which
/// context it applies in (groups the in-app overlay into sections and picks
/// which context's rows the generated Markdown table covers).
#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    /// The key combination as shown to the user, e.g. `"Ctrl+Shift+S"`.
    pub keys: &'static str,
    /// What the shortcut does. Also the wording of the manual's generated table
    /// (`docs/manual/appendix-b-keyboard-shortcuts.md`). Bold markers are allowed here.
    pub action: &'static str,
    /// Which context this shortcut is active in -- also the grouping key for
    /// both the overlay's sections and [`render_markdown_section`]'s per-
    /// context table.
    pub context: Context,
}

/// Grouping for [`Shortcut::context`]. `Global` matches `global_shortcuts`
/// (`ui/components/app/shortcut_scope.slint`, active anywhere in the window, unless a text
/// field has focus); `TierList` matches `editor_tier_table.slint`'s own
/// `table_focus` `FocusScope` (active only once the tier list has keyboard
/// focus).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Global,
    TierList,
    /// `solid_viewport.slint`'s own `viewport_focus` `FocusScope` -- the Design place's
    /// viewport, once it has keyboard focus (click into it first).
    Viewport,
    /// The tier list's inline angle cell and the inspector's Angle field, while they
    /// are being edited.
    AngleField,
    /// Cutting mode (`ui/models/cutting_mode.slint`'s `handle_key`): the full-window
    /// step-by-step screen, while it is open.
    CuttingMode,
}

impl Context {
    /// Every context, in the order the overlay and the manual list them.
    pub const ALL: [Self; 5] = [
        Self::Global,
        Self::TierList,
        Self::Viewport,
        Self::AngleField,
        Self::CuttingMode,
    ];

    /// The heading [`render_markdown_section`] and the overlay both use for
    /// this group.
    #[must_use]
    pub const fn heading(self) -> &'static str {
        match self {
            Self::Global => "Global",
            Self::TierList => "The Tier Table",
            Self::Viewport => "The Picture",
            Self::AngleField => "Angle Fields",
            Self::CuttingMode => "Cutting Mode",
        }
    }

    /// A short hint shown after the heading in the in-app overlay (empty for none).
    #[must_use]
    pub const fn note(self) -> &'static str {
        match self {
            Self::Global => "",
            Self::TierList | Self::Viewport => "click into it first",
            Self::AngleField => "while editing an angle",
            Self::CuttingMode => "while the cutting steps are open",
        }
    }
}

/// Every shortcut the editor implements, in display order within each [`Context`]. Feeds the
/// overlay and the manual (see the module docs).
pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        keys: "Ctrl+N",
        action: "New Design...",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+O",
        action: "Open...",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+S",
        action: "Save",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+Shift+S",
        action: "Save As...",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+Z",
        action: "Undo (the design open in the editor)",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+Y (or Ctrl+Shift+Z)",
        action: "Redo (the design open in the editor)",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+K / Ctrl+Shift+P",
        action: "Open the command palette: type to search the commands of the page on screen, Enter runs the highlighted one. Works even while a text field has focus.",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+Shift+K",
        action: "Keep the design as it is now as a trial (Advanced interface: History tab, Trials view), to compare or restore later. Works even while a text field has focus.",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+E",
        action: "Fold or unfold the side panel of the Design place; from Cutting Instructions or Files & Downloads, go to Design. Not Export -- \"Export Edited .asc\" has no keyboard shortcut of its own.",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+F",
        action: "Focus the library search box. The library is unfolded first.",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+Shift+F",
        action: "Focus the tier table's filter box (Advanced interface). From Cutting Instructions or Files & Downloads, go to Design first. The Tiers tab of the side panel is opened.",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+1 / Ctrl+2 / Ctrl+3",
        action: "Switch to Design, Cutting Instructions, or Files & Downloads.",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+Alt+1 / Ctrl+Alt+2 / Ctrl+Alt+3",
        action: "Open the side panel of the Design place on its Stone / Lighting / Render tab. The View menu and the panel's own tab row open them too.",
        context: Context::Global,
    },
    Shortcut {
        keys: "1 / 2 / 3 / 4 / 5",
        action: "Solid / Path-Traced / Solid + Path-Traced / Diagram / Ray-Traced view of the picture. Only while the Design place is on screen and no text field has focus; a short window that shows one pane at a time switches to the picture. The Diagram needs the design open in the editor.",
        context: Context::Global,
    },
    Shortcut {
        keys: "Ctrl+, (Ctrl+Comma)",
        action: "Open Preferences -- the Simple/Advanced interface, UI scale, high contrast, larger handles and tutorials. Not while a text field has focus.",
        context: Context::Global,
    },
    Shortcut {
        keys: "F5",
        action: "Solve (the design open in the editor) -- disabled while a solve is already running, so F5 cannot start a second one on top of it",
        context: Context::Global,
    },
    Shortcut {
        keys: "F1",
        action: "Help for this screen -- opens the manual at the page for what is on screen (the open tab of the side panel in the Design place, or the Cutting Instructions place). Works while a text field has focus.",
        context: Context::Global,
    },
    Shortcut {
        keys: "F6",
        action: "Move between a dialog and the guide card, while a lesson is open",
        context: Context::Global,
    },
    Shortcut {
        keys: "Esc",
        action: "On the Design place go back one step as the picture does, and dismiss the newest message; elsewhere only dismiss the message",
        context: Context::Global,
    },
    Shortcut {
        keys: "?",
        action: "Open this Keyboard Shortcuts overlay -- only while no text field has focus",
        context: Context::Global,
    },
    Shortcut {
        keys: "Up / Down",
        action: "Select the previous/next row (a real selection, not just a cursor -- it re-seeds the inspector immediately, same as clicking)",
        context: Context::TierList,
    },
    Shortcut {
        keys: "Home / End",
        action: "Select the first/last row",
        context: Context::TierList,
    },
    Shortcut {
        keys: "Page Up / Page Down",
        action: "Select 10 rows back/forward",
        context: Context::TierList,
    },
    Shortcut {
        keys: "Enter",
        action: "Select the highlighted row (redundant with Up/Down, kept for habit)",
        context: Context::TierList,
    },
    Shortcut {
        keys: "Delete",
        action: "Remove the highlighted row (not Backspace -- that key is left alone here, since it deletes the previous character in every text field of the app)",
        context: Context::TierList,
    },
    Shortcut {
        keys: "Ctrl+D",
        action: "Duplicate the highlighted row",
        context: Context::TierList,
    },
    Shortcut {
        keys: "Alt+Up / Alt+Down",
        action: "Move the highlighted row up/down in the table (and so in the cutting order of its side of the stone)",
        context: Context::TierList,
    },
    Shortcut {
        keys: "F2",
        action: "Open the highlighted row's angle cell for inline editing (name and other fields have no shortcut of their own)",
        context: Context::TierList,
    },
    Shortcut {
        keys: "Space",
        action: "Add/remove the highlighted row from the multi-select group (the keyboard twin of Ctrl+click -- Chapter 4)",
        context: Context::TierList,
    },
    Shortcut {
        keys: "Ctrl+click a row",
        action: "Add/remove that row from the multi-select group (batched angle nudging, or batch delete -- Chapter 4)",
        context: Context::TierList,
    },
    Shortcut {
        keys: "Shift+click a row",
        action: "Select every row between it and whichever row you selected last, replacing the current selection (Chapter 4)",
        context: Context::TierList,
    },
    Shortcut {
        keys: "Esc (list focused, nothing else open)",
        action: "Close an enlarged Diagram panel or the explanation of the figures; with neither open, clear the current tier selection",
        context: Context::TierList,
    },
    Shortcut {
        keys: "S",
        action: "Turn the Slice tool on or off (while Solid is selected, and not while a handle or a slice line is being dragged)",
        context: Context::Viewport,
    },
    Shortcut {
        keys: "M",
        action: "Pick the corner the selected tier is cut to, or leave pick mode (while Solid is selected)",
        context: Context::Viewport,
    },
    Shortcut {
        keys: "Right / Down / Left / Up (in pick mode)",
        action: "Step to the next or the previous corner ring",
        context: Context::Viewport,
    },
    Shortcut {
        keys: "Enter (in pick mode)",
        action: "Cut the tier to the corner of the lit ring",
        context: Context::Viewport,
    },
    Shortcut {
        keys: "F",
        action: "While a slice tier is shown but not yet kept: flip which side of your line is cut away",
        context: Context::Viewport,
    },
    Shortcut {
        keys: "Enter",
        action: "While a slice tier is shown but not yet kept: keep it as one undo step",
        context: Context::Viewport,
    },
    Shortcut {
        keys: "Esc",
        action: "Go back one step: a handle drag or a slice line being drawn, an enlarged Diagram panel, the explanation of the figures, Pick mode, a slice tier not yet kept, Slice mode. With none of those, clear the tier selection.",
        context: Context::Viewport,
    },
    Shortcut {
        keys: "Up / Down",
        action: "Select the previous/next tier (not while a slice tier waits to be kept)",
        context: Context::Viewport,
    },
    Shortcut {
        keys: "Page Up / Page Down",
        action: "Select the tier 10 places back/forward",
        context: Context::Viewport,
    },
    Shortcut {
        keys: "Shift (while dragging a handle)",
        action: "Switch the angle and depth handles to their fine snapping step",
        context: Context::Viewport,
    },
    Shortcut {
        keys: "Up / Down",
        action: "Change the angle by 0.1 degrees",
        context: Context::AngleField,
    },
    Shortcut {
        keys: "Shift+Up / Shift+Down",
        action: "Change the angle by 1 degree",
        context: Context::AngleField,
    },
    Shortcut {
        keys: "Ctrl+Up / Ctrl+Down",
        action: "Change the angle by 0.01 degrees",
        context: Context::AngleField,
    },
    Shortcut {
        keys: "Mouse wheel",
        action: "Change the angle by 0.1 degrees. Over the tier table's angle cell this only works while the cell is open for editing, or while you hold Ctrl; otherwise the wheel scrolls the table.",
        context: Context::AngleField,
    },
    Shortcut {
        keys: "Enter",
        action: "Commit the value and close the cell (the tier table's inline cell only)",
        context: Context::AngleField,
    },
    Shortcut {
        keys: "Esc",
        action: "Close the cell without committing (the tier table's inline cell only)",
        context: Context::AngleField,
    },
    Shortcut {
        keys: "Left / Right",
        action: "Go to the previous/next cutting step",
        context: Context::CuttingMode,
    },
    Shortcut {
        keys: "Page Up / Page Down",
        action: "Go to the previous/next cutting step",
        context: Context::CuttingMode,
    },
    Shortcut {
        keys: "Up / Down",
        action: "Scroll the page",
        context: Context::CuttingMode,
    },
    Shortcut {
        keys: "Space / D",
        action: "Mark the step done and go on to the next one (a step that is already done is just passed)",
        context: Context::CuttingMode,
    },
    Shortcut {
        keys: "Esc",
        action: "Leave cutting mode (while the Reset Progress question is showing, Esc cancels the question instead)",
        context: Context::CuttingMode,
    },
];

/// Renders the [`SHORTCUTS`] rows of `context` as a Markdown `| Shortcut | Action |` table.
/// There is no trailing newline, so a caller composing several sections sets the spacing.
#[must_use]
pub fn render_markdown_section(context: Context) -> String {
    let mut out = String::from("| Shortcut | Action |\n| --- | --- |");
    for row in SHORTCUTS.iter().filter(|s| s.context == context) {
        out.push('\n');
        out.push_str("| ");
        out.push_str(row.keys);
        out.push_str(" | ");
        out.push_str(row.action);
        out.push_str(" |");
    }
    out
}

/// Pushes [`SHORTCUTS`] into `ShortcutsModel.shortcuts` once, at startup, before the library is
/// opened (`main_window::callbacks::setup_without_library`). The overlay's open and close state
/// lives in `ui/models/shortcuts.slint`, so it needs no Rust callback.
pub(in crate::gui) fn setup_shortcuts_overlay(ui: &crate::MainWindow) {
    use slint::{ComponentHandle as _, ModelRc, VecModel};
    // Grouped by context, in `Context::ALL` order: the overlay starts a new heading
    // whenever the context changes from one row to the next.
    let items: Vec<crate::ShortcutItem> = Context::ALL
        .iter()
        .flat_map(|&context| SHORTCUTS.iter().filter(move |row| row.context == context))
        .map(|row| crate::ShortcutItem {
            keys: row.keys.into(),
            // The table doubles as the manual's Markdown, where `**bold**` is valid; the
            // overlay shows plain `Text`, so the markers would print literally.
            action: row.action.replace("**", "").into(),
            context: row.context.heading().into(),
            context_note: row.context.note().into(),
        })
        .collect();
    ui.global::<crate::ShortcutsModel>()
        .set_shortcuts(ModelRc::new(VecModel::from(items)));
    setup_shortcuts_copy_markdown(ui);
}

/// "Copy as Markdown" (`shortcut_overlay.slint`'s header button). The only non-test caller
/// of [`render_markdown_section`]. The manual's generated blocks are checked against the same
/// function by the `appendix_b_generated_blocks_match_the_shortcut_table` test.
fn setup_shortcuts_copy_markdown(ui: &crate::MainWindow) {
    use slint::ComponentHandle as _;
    use std::fmt::Write as _;
    let ui_weak = ui.as_weak();
    ui.global::<crate::ShortcutsModel>()
        .on_copy_markdown(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let mut markdown = String::new();
            for (index, context) in Context::ALL.into_iter().enumerate() {
                if index > 0 {
                    markdown.push_str("\n\n");
                }
                let _ = write!(markdown, "## {}\n\n", context.heading());
                markdown.push_str(&render_markdown_section(context));
            }
            crate::gui::library::clipboard::copy_to_clipboard_with_toast(
                &ui,
                markdown,
                "Shortcut table copied to clipboard!".to_owned(),
            );
        });
}

#[cfg(test)]
mod escape_tests;
#[cfg(test)]
mod overlay_tests;

#[cfg(test)]
mod tests;
