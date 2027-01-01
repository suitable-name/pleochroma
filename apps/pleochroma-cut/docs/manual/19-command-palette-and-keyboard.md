# 19. The Command Palette and the Keyboard

## What You Will Do

Pleochroma Cut has a lot of actions, and only a few of them have a key of their own.
The *command palette* is one small window that lists the actions of the page you are on. You type a few
letters of what you want, press Enter, and it happens: no hunting through menus,
tabs and panels, and no mouse needed. This chapter covers how to open it, how the
search behaves, what the rows tell you, which actions it offers, and where it stops.
The shortcuts that do have their own key are collected at the end and in Appendix B.

## Opening the Palette

![The command palette with the query export.](../../../../assets/command_palette.png)

There are three ways, and they all do the same thing:

- Press Ctrl+K.
- Press Ctrl+Shift+P.
- Choose **Edit > Command Palette... (Ctrl+K)** in the menu bar.

The two key presses work *anywhere in the window, even while you are typing in a text
field*, because neither of them types a character. The menu item is grayed out only
while one of the confirmation dialogs (unsaved changes, overwrite, close) or the
start-up restore question is on screen: answer that first.

The palette opens in the middle of the window with the cursor already in its search
box, so you can start typing at once.

**It lists what belongs to the page you are on.** In the Design place you get the designing
commands (tiers, Solve, Optimize, Undo, the view modes and the inspector tabs), the side
panel's tabs and the render settings. The Cutting Instructions
tab offers its instructions commands (Edit as Text, Cutting Mode, Copy Cutting Instructions, the cutting sheet and
diagram exports). File, Help, the library and interface commands are there on every page.
A command that takes you to the page already on screen is left out, and **Cancel Solve**,
**Cancel Deep Solve** and **Cancel Optimize** appear on every page, but only while that work runs.
To reach a designing command from another page, run **Go to Design** first.

While the picture shows a library design or a render job's view instead of the design
open in the editor, the designing commands (every tier and solve command, Undo and Redo,
Keep as Trial, Save as Variant, Angle Sweep, the Diagram, Slice, Pick Meet, Snap and the
inspector tabs) stay listed but dimmed with "Go back to your own design first".
**Show Design** hands the picture back to the editor's design. The view modes Solid,
Path-Traced, Ray-Traced and Solid and Path-Traced, the render settings and the export
commands work on any picture.

## Searching

Type a few letters of the action's name. The list narrows as you type and the best
match is highlighted at the top.

- **The search is forgiving.** The letters only have to appear in order, not next to
  each other. `sv` finds **Save**, `dsolve` finds **Deep Solve** (Advanced interface), and an
  abbreviation such as `exgcs` finds **Export as Gem Cut Studio (.gcs)...**
- **Capitals do not matter.**
- The start of a word counts for more than a letter in the middle of one, so `od`
  ranks a title with words starting O and D above a title that merely contains an o
  followed later by a d.
- **Every word you type has to match.** `export png` finds only commands that mention
  both. This is the quickest way to narrow a long family such as the export commands.
- **A match in the title beats a match in the hidden search words.** Each command also
  carries a few alternative words, so `revert` finds Undo, and `documentation` finds
  the User Manual. The category (File, Edit, View and so
  on) is searched too, so typing `view` lists the view commands.
- A shorter title beats a longer one when the match is otherwise equal: **Save** is
  listed above **Save As...** when you type `save`.
- When two commands match equally well, they keep the same order as in the list below,
  so the result of a search never jumps around.

If nothing matches, the palette says so and shows no rows. Clear a few letters and the
list returns.

## Moving Around and Choosing

| Key | What it does |
| --- | --- |
| Up / Down | Move the highlight one row. At the end of the list it wraps round to the other end. |
| Page Up / Page Down | Move the highlight a page (eleven rows) at a time, without wrapping. |
| Home / End | Jump to the first / last row. |
| Enter | Run the highlighted command. |
| Esc | Close the palette without doing anything. |
| Ctrl+K or Ctrl+Shift+P | Close the palette again (the keys open and close it). |

Pointing at a row with the mouse highlights it, and clicking a row runs it. Clicking
outside the palette's card closes it. Tab does nothing in the palette: the search box
is the only place that takes typing, so you cannot lose your place, and the rows are
chosen with Up and Down, the way a drop-down list is. Every row tells a screen reader
its name, its category, its shortcut and, when it is dimmed, why; hover a row for the
same words in a tooltip.

The list scrolls to keep the highlighted row visible, and shows at most twelve rows at
a time. The bottom line of the card reminds you of the keys and says how many commands
match.

## Recent Commands

Before you type anything, the palette shows the commands you ran lately first, newest
at the top (up to eight), followed by everything else, grouped by category and sorted
by name. If you do the same few things all day, such as Solve and Save, they are
already at the top when you press Ctrl+K.

This memory lives only as long as the app is running. It is not saved, so each start
begins with the plain category order. Cancelling out of the palette does not count as
running a command, and neither does choosing a command that turns out to be
unavailable.

## Why Some Rows Look Dim

A row that cannot run right now is not hidden: it is shown dimmed with a short reason
under its name. That way you can see that the command exists and what it is waiting
for. Examples:

| Reason | Meaning |
| --- | --- |
| Open or create a design first | The command works on the design in the editor, and there is none yet. |
| Select a tier first | The command needs a selected tier (for example Duplicate Selected Tier). |
| Nothing to undo / Nothing to redo | The history is empty in that direction. |
| Wait for Optimize to finish | Another long job is running, and this command would get in its way. The reason names the job. |
| Set a Baseline first | Compare to Baseline needs a Baseline (Chapter 14). A Baseline is set when a design opens, so this shows only before a design has one. |
| Deep Solve needs this design's printed proportions. Enter the figures from its published source | Deep Solve compares the design with the proportions its source prints (Chapter 8). |
| Select a design in the library first | Load Selected Library Design needs a highlighted design. A click on a library row opens it already; the command opens the selection in every state, with the Save / Discard / Cancel question. |
| Go back to your own design first | The picture shows a library design or a render job's view, and the command works on the design open in the editor. Run Show Design, or press "Back to ‹name›". |
| Leave the Diagram view first | Slice mode needs the 3D picture, not the flat diagram. |
| Already using the Simple interface | You are already in the interface the command would switch to. |
| No render jobs yet | Load Job View... needs at least one job in the Render Jobs window (Chapter 23). |
| No job view is showing | Back to My View works only while a job's view is shown on the Design place's picture. |
| The job cannot be updated from this view right now | Update Job from This View needs a job view on screen and the job not rendering. |
| The material check set cannot be queued right now | Queue Material Check Set needs a design open and the RI chart's conditions met (Chapter 6). |
| Locked by the guide | A guide or tutorial step has locked this control (Chapters 7 and 22). |
| Switch to the Advanced interface first | What the command opens or works on exists only in the Advanced interface, for example the History tab's Variants view (Chapter 17). |

Picking a dimmed command does not close the palette. It shows a short message instead,
"‹command› is not available right now. ‹reason›.", so you learn why, and you can go on
typing to pick something else.

The palette follows exactly the same rules as the buttons and menus. It never lets you
do something the matching button would refuse; this includes the guide's locks, which
apply to the palette as strictly as they apply to the controls themselves.

## What Happens When a Command Runs

The palette closes first, and the command starts a fraction of a second later. This is
deliberate: a command that opens a dialog (New Design..., Preferences..., Retarget...)
would otherwise lose the keyboard focus to the palette's closing. After the command has
run, keyboard shortcuts such as F5 and Ctrl+Z work again at once, without clicking
into the window first.

**A command shows you the place where its result appears.** The same rule holds for
the keys, the menus and the buttons:

- An action whose controls live in one area opens that area. **Add Tier** shows the
  inspector's Tier tab, **Filter Tiers** puts the cursor in the tier table's filter box,
  **Optimize** shows the Optimize tab's Search view with the weights it runs with, and a
  view mode or **Toggle Slice Mode** shows the 3D picture. Whatever is folded on the way
  (the tier table, the inspector, the side panel) is unfolded, and **Filter Tiers** opens the
  side panel's Tiers tab first. On a short, narrow window the Design place
  shows one pane at a time, **3D View** or **Tier Editor**; the command switches to the
  pane it needs. **Pick Meet Point** switches to the 3D View for the pick and goes back
  to the Tier Editor afterwards.
- A dialog that floats over every page does not move you while it is open (New
  Design..., Export Render Image..., Edit as Text..., RI Chart...). When
  it commits, you are taken to the result if you could not see it otherwise: applying
  the instructions text from the Files & Downloads place shows the Design place.
- Work that finishes later does not pull you away from what you are doing. When
  Optimize finishes, a message says so; the inspector switches to the Optimize tab only
  if it is folded, already on that tab, or the Design place is not on screen, and never
  while you are typing in a field.
- Nothing moves when the result is already on screen, and a guide's lock always wins: a
  command never takes you to a place the current guide step has locked.

## What the Palette Offers

The commands are grouped in seven categories, each shown as a small label on the right
of the row. A command marked (Advanced interface) runs only in the Advanced interface.

- **File.** **New Design...**, **Open...**, **Save**, **Save As...**,
  **Save as Variant...** (Advanced interface, Chapter 18),
  **Load Selected Library Design**, **Export Edited .asc...**,
  **Export as Gem Cut Studio (.gcs)...**, **Copy Cutting Instructions**,
  **Export Cutting Sheet (HTML)...**, **Export Cutting Sheet (PDF)...**,
  **Export Diagram (PNG)...**, **Show Last Saved File in Folder**.
- **Edit.** **Undo**, **Redo**,
  **Keep as Trial** (Ctrl+Shift+K, Advanced interface, Chapter 18),
  **Edit as Text...** (Chapter 11), **Preferences...**, **Use the Simple Interface**,
  **Use the Advanced Interface**.
- **View.** **Go to Design**, **Go to Cutting Instructions**, **Go to Files & Downloads**,
  **Show Design**, **Fold or Unfold the Side Panel** (Ctrl+E), **Solid View**,
  **Path-Traced View**, **Ray-Traced View**, **Solid and Path-Traced View**,
  **Diagram View**, **Inspector: Tier Tab**, **Inspector: Preform Tab**,
  **Inspector: Optimize Tab**, **Inspector: History Tab**,
  **Inspector: Variants** (Advanced interface, Chapter 18),
  **Show or Hide the Library Panel**, **Toggle Slice Mode**, **Pick Meet Point**,
  **Toggle Snap for Angle and Depth**, **Stone Properties...**,
  **Lighting & Environment...**, **Render & Output...** (these last three open the
  Stone, Lighting and Render tabs of the side panel),
  **Render Settings...** (the same as Render & Output...).
- **Tiers.** **Add Tier**, **Add Concave Tier**, **Add Culet Facets**,
  **Add Break Facets**, **Split Selected Tier**, **Merge Selected Tier With Another**
  (the last four cut to a meet point, Chapter 34), **Duplicate Selected Tier**,
  **Delete Selected Tier**, **Move Selected Tier Earlier**, **Move Selected Tier Later**,
  **Adopt All Imported Meets**, **Adopt Imported Meets of Selected Tiers**,
  **Filter Tiers** (Advanced interface), **Clear Tier Selection**.
- **Solve.** **Solve**, **Cancel Solve**, **Deep Solve**, **Cancel Deep Solve**,
  **Optimize**, **Cancel Optimize**, **Explore Paths** (Chapter 31), **Retarget...**,
  **Set as Baseline**, **Compare to Baseline**, **Compute Tilt Curves**,
  **Auto-solve: Off**, **Auto-solve: 150 ms**, **Auto-solve: 300 ms**,
  **Auto-solve: 1 s**, **Auto-solve: 3 s**.
- **Tools.** **Plan Rough...**, **Angle Sweep...** (Chapter 21),
  **Cutting Mode...** (Chapter 20), **Regenerate Preview Images...**,
  **Regenerate Tilt Curves...**, **Compute RI Ranges...** (Chapter 6),
  **Regenerate Both Previews and Tilt Curves...**,
  **Show the Running Library Batch** (Chapter 2),
  **Selected Library Design: Generate Previews**,
  **Selected Library Design: Compute Tilt Curves**,
  **Selected Library Design: Ignore or Un-Ignore**,
  **Selected Library Design: Exclude from or Include in Planner**,
  **Selected Library Design: Delete...**, **Reload Library**, **Remote Rendering...**,
  **Tilt Chart**, **New or Edit Gem Material...**, **Export Render Image...**,
  **Render Jobs...**, **Load Job View...** (Chapter 23), **Back to My View**,
  **Update Job from This View**, **RI Chart...**,
  **Queue Material Check Set** (Chapter 6).
- **Help.** **User Manual**, **Help for This Screen** (F1), **Glossary**,
  **Keyboard Shortcuts**, **Material Reference...**, **Guide: New Design Walkthrough**,
  **Tutorials...**, **Build the Selected Library Design**,
  **Welcome Tour** (Chapter 22).

Every command that has a key of its own shows that key at the right-hand end of its
row, so the palette also teaches you the shortcuts: look at what you ran, and use the
key next time.

**Ray-Traced View** selects the picture's deterministic renderer (key 5). Keys 1–4
select Solid, Path-Traced, Solid + Path-Traced and Diagram.

Where a command is a pair of states (Simple and Advanced interface, Slice mode, Snap,
the Library panel), the palette flips the same setting the matching button flips, so
the button and the palette never disagree.

## The Shortcuts Worth Learning

You never need to learn any of these, because the palette finds the commands of the page you are on. The ones
below are the ones people use all day. Appendix B lists every one, grouped by where it
works, and the in-app **Help > Keyboard Shortcuts** window (or the ? key) shows the same
list.

| Area | Keys |
| --- | --- |
| File | Ctrl+N New, Ctrl+O Open, Ctrl+S Save, Ctrl+Shift+S Save As |
| History | Ctrl+Z Undo, Ctrl+Y (or Ctrl+Shift+Z) Redo, Ctrl+Shift+K Keep as Trial |
| Solving | F5 Solve |
| Places | Ctrl+1, Ctrl+2, Ctrl+3 switch the three places (Design, Cutting Instructions, Files & Downloads) |
| Side panel | Ctrl+E folds and unfolds it, and goes to Design from the other two places; Ctrl+Alt+1, Ctrl+Alt+2, Ctrl+Alt+3 open its Stone, Lighting and Render tabs |
| Picture | 1, 2, 3, 4, 5 switch the view; S toggles Slice mode |
| Tier table | Up / Down, Home / End, Delete, Ctrl+D, Alt+Up / Alt+Down, F2 |
| Search | Ctrl+F focuses the library search and unfolds the library; Ctrl+Shift+F focuses the tier filter and opens the side panel's Tiers tab |
| Everywhere | Ctrl+K opens the palette, Ctrl+, opens Preferences, Esc backs out, ? shows the shortcuts |

A key that types a character (a digit, S, ? or a comma) does nothing while you are
typing in a text field, so you can still type those characters. That is another reason
to keep Ctrl+K in mind: it works even then.

## Limits of the Palette

- It lists *actions*, not data. It does not search your library designs, your tiers
  or your files by name; the library's search box and the tier table's filter do
  that. **Filter Tiers** (Ctrl+Shift+F) is the palette's way to jump to the
  filter.
- There is no **Open Recent** list in it; use the **File** menu for that.
- The import commands are not in the palette; use **Import** in the top bar.
- It does not press the buttons inside a dialog. Open the dialog from the palette, then
  use its own fields and buttons.
- It does not move the camera. Orbiting, zooming, moving the light and moving the stone
  within the picture (middle-drag, or Ctrl and drag) use mouse gestures (Chapter 2).
  **Reset Camera** and the named views in the picture's **View** menu center the
  stone again.
- While a confirmation question (unsaved changes, overwrite, close) is on screen,
  the menu item is grayed out. Answer the question before you start anything else.
- The recent-commands list is forgotten when you close the app.

## Troubleshooting

| Symptom | Likely cause | What to do |
| --- | --- | --- |
| Ctrl+K does nothing | A dialog or another window has the keyboard, so the main window never sees the key | Click the main window (or close the other dialog) and press Ctrl+K again; or use Edit > Command Palette.... |
| A command is dim although it should work | One of its conditions is not met | Read the reason under its name; it names the missing condition. |
| A key such as S or 1 does nothing | A text field has the focus | Click an empty part of the window, or press Esc, then press the key again. |
| The palette does not list a command you remember | It is a button inside a dialog, or an import | See "Limits of the Palette" above. |
