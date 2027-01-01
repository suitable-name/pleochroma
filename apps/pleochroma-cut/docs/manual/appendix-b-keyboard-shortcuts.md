# Appendix B: Keyboard Shortcuts

A set of global shortcuts work anywhere in the window (unless a text field
currently has focus and would otherwise consume the key, e.g. typing a
digit into a search box). A few of these, Undo, Redo and F5 (Solve), do nothing until a design is open in the editor.

**Not every action has a key.** Press Ctrl+K (or Ctrl+Shift+P) to open the
command palette, type a few letters of what you want, and press Enter: the
commands of the page on screen are reachable that way, by name, without the
mouse. Chapter 19 describes it.

The same lists are in the program: **Help > Keyboard Shortcuts**, or press **?** while no text
field has the focus.

## Global

<!-- SHORTCUTS_GLOBAL:BEGIN -->
| Shortcut | Action |
| --- | --- |
| Ctrl+N | New Design... |
| Ctrl+O | Open... |
| Ctrl+S | Save |
| Ctrl+Shift+S | Save As... |
| Ctrl+Z | Undo (the design open in the editor) |
| Ctrl+Y (or Ctrl+Shift+Z) | Redo (the design open in the editor) |
| Ctrl+K / Ctrl+Shift+P | Open the command palette: type to search the commands of the page on screen, Enter runs the highlighted one. Works even while a text field has focus. |
| Ctrl+Shift+K | Keep the design as it is now as a trial (Advanced interface: History tab, Trials view), to compare or restore later. Works even while a text field has focus. |
| Ctrl+E | Fold or unfold the side panel of the Design place; from Cutting Instructions or Files & Downloads, go to Design. Not Export -- "Export Edited .asc" has no keyboard shortcut of its own. |
| Ctrl+F | Focus the library search box. The library is unfolded first. |
| Ctrl+Shift+F | Focus the tier table's filter box (Advanced interface). From Cutting Instructions or Files & Downloads, go to Design first. The Tiers tab of the side panel is opened. |
| Ctrl+1 / Ctrl+2 / Ctrl+3 | Switch to Design, Cutting Instructions, or Files & Downloads. |
| Ctrl+Alt+1 / Ctrl+Alt+2 / Ctrl+Alt+3 | Open the side panel of the Design place on its Stone / Lighting / Render tab. The View menu and the panel's own tab row open them too. |
| 1 / 2 / 3 / 4 / 5 | Solid / Path-Traced / Solid + Path-Traced / Diagram / Ray-Traced view of the picture. Only while the Design place is on screen and no text field has focus; a short window that shows one pane at a time switches to the picture. The Diagram needs the design open in the editor. |
| Ctrl+, (Ctrl+Comma) | Open Preferences -- the Simple/Advanced interface, UI scale, high contrast, larger handles and tutorials. Not while a text field has focus. |
| F5 | Solve (the design open in the editor) -- disabled while a solve is already running, so F5 cannot start a second one on top of it |
| F1 | Help for this screen -- opens the manual at the page for what is on screen (the open tab of the side panel in the Design place, or the Cutting Instructions place). Works while a text field has focus. |
| F6 | Move between a dialog and the guide card, while a lesson is open |
| Esc | On the Design place go back one step as the picture does, and dismiss the newest message; elsewhere only dismiss the message |
| ? | Open this Keyboard Shortcuts overlay -- only while no text field has focus |
<!-- SHORTCUTS_GLOBAL:END -->

## Ctrl+Alt+1 / 2 / 3 — The Side Panel

Ctrl+Alt+1, Ctrl+Alt+2 and Ctrl+Alt+3 open the side panel of the Design place on its
**Stone**, **Lighting** and **Render** tab (Chapter 33). They bring the Design place
forward if another place is showing. Pressing the shortcut of the tab that is already
open leaves it open (use the fold button, **Ctrl+E** or the View menu's **Fold the Side
Panel Away** to fold it to its rail). **Ctrl+E** folds and unfolds the panel; **Ctrl+Shift+F**
opens the **Tiers** tab and puts the cursor in the tier table's filter box (Advanced
interface), from any place too. On a keyboard
where AltGr+digit types the characters ¹ ² ³, those work as well. These are separate
from Ctrl+1/2/3 above (the places): the extra Alt picks the panel's tab.

## Plain 1 / 2 / 3 / 4 / 5 — Picture View Modes

While the Design place is on screen, the unmodified digit keys **1**, **2**, **3**,
**4**, and **5** switch the picture's view — Solid, Path-Traced, Solid + Path-Traced,
Diagram, and Ray-Traced respectively (Chapter 13). The Diagram needs the design open in
the editor, so **4** does nothing while the picture shows a library design. The
places need Ctrl (Cmd on macOS): Ctrl+1, Ctrl+2 and Ctrl+3 open Design, Cutting
Instructions and Files & Downloads, while the plain digits change only the view of the
picture, and only on the Design place. On a short, narrow window the Design place shows one pane at a time
(**3D View** or **Tier Editor**); a digit pressed in the Tier Editor pane
switches to the 3D View, so the mode it sets is seen. Like every other
shortcut here, a focused text field swallows the plain digit for itself first.

Escape's window-level behavior above only fires when nothing more
specific already handled the key first — the tier table's own Escape, the
inline angle cell's Escape, and the New Design dialog's Escape (below) all
take priority over it while they have focus.

The menu bar has the menus **File**, **Edit**, **View**, **Library** and **Help**. It
repeats the file actions, Undo and Redo above and adds, for example,
**Edit > Preferences...**, **Edit > Command Palette... (Ctrl+K)**,
**Help > User Manual** (this manual, in the program's own window) and
**Help > Glossary**. The Undo/Redo menu items (and
their hover hints on the command bar) say what they will actually do, e.g.
*Undo: Set P1 angle to -41.0 degrees*, once there is something to undo or
redo.

The library list is keyboard-navigable once it has focus: Up and Down
move a highlight ring between the cards, and Enter opens the highlighted
design, as a click does.

## The Tier Table

The Tiers tab's tier table is keyboard-navigable once it has focus (click
into it first) — see Chapter 4, "Keyboard Navigation in the Tier Table,"
for the full walkthrough:

<!-- SHORTCUTS_TIER_LIST:BEGIN -->
| Shortcut | Action |
| --- | --- |
| Up / Down | Select the previous/next row (a real selection, not just a cursor -- it re-seeds the inspector immediately, same as clicking) |
| Home / End | Select the first/last row |
| Page Up / Page Down | Select 10 rows back/forward |
| Enter | Select the highlighted row (redundant with Up/Down, kept for habit) |
| Delete | Remove the highlighted row (not Backspace -- that key is left alone here, since it deletes the previous character in every text field of the app) |
| Ctrl+D | Duplicate the highlighted row |
| Alt+Up / Alt+Down | Move the highlighted row up/down in the table (and so in the cutting order of its side of the stone) |
| F2 | Open the highlighted row's angle cell for inline editing (name and other fields have no shortcut of their own) |
| Space | Add/remove the highlighted row from the multi-select group (the keyboard twin of Ctrl+click -- Chapter 4) |
| Ctrl+click a row | Add/remove that row from the multi-select group (batched angle nudging, or batch delete -- Chapter 4) |
| Shift+click a row | Select every row between it and whichever row you selected last, replacing the current selection (Chapter 4) |
| Esc (list focused, nothing else open) | Close an enlarged Diagram panel or the explanation of the figures; with neither open, clear the current tier selection |
<!-- SHORTCUTS_TIER_LIST:END -->

A single click on a row (or its angle cell) selects it; *double-click*
the angle cell (or press F2 on the selected row) to edit it in place.

## The Picture

The Design place's picture (Chapter 13) has its own keys, active once you
have clicked into it. The first seven belong to the Slice and Pick
Meet tools (Chapter 13); while pick mode is on, the arrow keys step from
corner to corner and Enter chooses the lit one:

<!-- SHORTCUTS_VIEWPORT:BEGIN -->
| Shortcut | Action |
| --- | --- |
| S | Turn the Slice tool on or off (while Solid is selected, and not while a handle or a slice line is being dragged) |
| M | Pick the corner the selected tier is cut to, or leave pick mode (while Solid is selected) |
| Right / Down / Left / Up (in pick mode) | Step to the next or the previous corner ring |
| Enter (in pick mode) | Cut the tier to the corner of the lit ring |
| F | While a slice tier is shown but not yet kept: flip which side of your line is cut away |
| Enter | While a slice tier is shown but not yet kept: keep it as one undo step |
| Esc | Go back one step: a handle drag or a slice line being drawn, an enlarged Diagram panel, the explanation of the figures, Pick mode, a slice tier not yet kept, Slice mode. With none of those, clear the tier selection. |
| Up / Down | Select the previous/next tier (not while a slice tier waits to be kept) |
| Page Up / Page Down | Select the tier 10 places back/forward |
| Shift (while dragging a handle) | Switch the angle and depth handles to their fine snapping step |
<!-- SHORTCUTS_VIEWPORT:END -->

## Angle Fields

While the tier table's inline angle cell is open for editing, or the
inspector's own Angle field has focus:

<!-- SHORTCUTS_ANGLE_FIELD:BEGIN -->
| Shortcut | Action |
| --- | --- |
| Up / Down | Change the angle by 0.1 degrees |
| Shift+Up / Shift+Down | Change the angle by 1 degree |
| Ctrl+Up / Ctrl+Down | Change the angle by 0.01 degrees |
| Mouse wheel | Change the angle by 0.1 degrees. Over the tier table's angle cell this only works while the cell is open for editing, or while you hold Ctrl; otherwise the wheel scrolls the table. |
| Enter | Commit the value and close the cell (the tier table's inline cell only) |
| Esc | Close the cell without committing (the tier table's inline cell only) |
<!-- SHORTCUTS_ANGLE_FIELD:END -->

The shortcuts of the tier table above act on the open design, so like Undo, Redo and F5
they do nothing until a design is open in the editor.

## Cutting Mode

While cutting mode (Chapter 20) covers the window, it takes the keyboard. A key
held together with Ctrl, Alt or the Windows key does nothing there:

<!-- SHORTCUTS_CUTTING_MODE:BEGIN -->
| Shortcut | Action |
| --- | --- |
| Left / Right | Go to the previous/next cutting step |
| Page Up / Page Down | Go to the previous/next cutting step |
| Up / Down | Scroll the page |
| Space / D | Mark the step done and go on to the next one (a step that is already done is just passed) |
| Esc | Leave cutting mode (while the Reset Progress question is showing, Esc cancels the question instead) |
<!-- SHORTCUTS_CUTTING_MODE:END -->

## Elsewhere

The New Design dialog accepts Enter to click Create (once every field
validates) and Escape to Cancel.
In the Gem Material Editor and in Edit Metadata, Enter saves and Escape closes; both ask first when something was changed and you close.

Most other actions described in this manual have no key of their own. They
are still reachable without the mouse: press Ctrl+K, type part of the
action's name, and press Enter (Chapter 19). Individual dialog buttons are
the exception; the palette lists actions, not the buttons inside a dialog.

The camera and light controls of the picture (Chapter 2) are mouse
gestures — left-drag to orbit, middle-drag or Ctrl+left-drag (Cmd on macOS) to move the
stone within the picture, right-drag or Shift+left-drag to move the
light (or to turn the HDR map, when one is loaded), Alt+left-drag or Ctrl+Shift+left-drag to
turn the stone itself freely, the way the orbit turns it, scroll to zoom — not keyboard shortcuts.
Reset Camera and the named views (Front, Top) center the stone again; they keep its Stone Pose. The Design place's
picture (Chapter 13) uses that one orbit/pan/zoom camera in its Solid/Path-Traced/Solid + Path-Traced/Ray-Traced modes, and shows and turns a posed stone in all of them; its Diagram mode instead
drags to pan and scrolls to zoom its own image, with a Reset View button
to snap both back.

On a selected facet in the picture's Solid view (alone or with a tracer), the angle, depth and index handles are dragged with the left mouse
button (Chapter 13). While a handle is being dragged, Shift switches the
angle and depth snapping to its fine step, and Escape cancels the drag
and restores the design; with nothing being dragged, Escape goes back one
step at a time and clears the selection last.

The picture's own keys, including S, F, Enter and Esc of the Slice tool and M of the Pick Meet tool,
are in the table under "The Picture".

## Next Steps

Appendix C tables every built-in render material's optical properties.
