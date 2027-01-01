# 31. Design Paths

## What You Will Do

This chapter covers **Design Paths**, called **Paths** on the screen: a way to ask *what else could this design be?* It reads the pattern of the stone, names what looks weak in it, tries structural changes that Optimize cannot make (more facets, split or merged tiers, another table, turned index sets), keeps only the ones a cutter can still cut, and shows each as a card with two pictures, one sentence, badges and figures. It covers what the app sees, what may change, how far to look, running and stopping, the gallery and its cards, the detail page, preview, compare, apply and undo, what was tried, scoring on a render server, the pop-out window, and what the Simple and the Advanced interface show. Where a figure of Paths also shows elsewhere (Checks, Optimize, Compare, Trials, the live figures, Optical Diagnostics), those chapters have a short section about it, and this chapter points to them.

Paths never changes your design by itself. A path is a proposal; only **Apply** changes the design, as one undo step.

## What Paths Is For

Optimize (Chapter 8) turns facet angles and nothing else. It cannot add a tier, cannot move an index position and cannot see where on the face a weakness is. A design can have good figures and still look flat in one place: the center goes dark when you look straight down, or the whole face changes little when the stone is rocked. Paths looks for those cases and tries the changes that can fix them.

| | Optimize | Design Paths |
|---|---|---|
| Question | *Which angles are best for this target?* | *Which different ways forward exist?* |
| What may change | Angles; the depth of a pinned tier follows its angle | Tiers added, split, merged or removed; index sets; the table and the crown; then the angles |
| Target | One weighted score | No single score: each path names the weakness it addresses and what it costs |
| Result | One to five candidates near one best point | Up to ten paths that differ from one another in the kind of change and in their figures |
| Cutting | The meet network is kept by projection | Every path is checked again for meet points, a level girdle and facets large enough to polish |

Use Paths when Optimize returns *no change*, when a Check or a weakness remains that angles cannot fix, or when you want to see what else the design could be.

## Starting Paths

Paths never starts by itself. A run starts only when you click **Explore Paths**.

- **Advanced interface:** the Optimize tab has a segment **Search | Tune | Paths**. Choose **Paths**.
- **Simple interface:** the Optimize tab has a button **Explore Paths...** under the **Optimize** button. It opens the Paths view, which starts with the link **‹ Back to Optimize**.
- **From a Check:** when the Checks list (Chapter 5) shows the pattern note, its button **Explore Paths** opens the Paths view.
- **After Optimize:** when a run ends with no change or with a small gain, the result shows an **Explore Paths** link (Chapter 8).
- **From a path:** **Explore Further** in a card's menu starts a new run from that path's design (see below).
- **The command palette:** **Explore Paths** is there too (Chapter 19).

While a guided lesson locks the Advanced tools (Chapter 22), Paths is locked too, and the pattern note in the Checks list shows without its button. A run is refused while Solve, Deep Solve, Optimize or another Paths run is active.

## What the App Sees

At the top of the Paths view, **WHAT THE APP SEES** lists the weaknesses the app finds in the pattern of your design, the most severe first. Click **Look at This Design** to read the design first (it takes a few seconds; the line under the button says so and says that the figures are rated under the grading tray). You do not have to: the first stage of every run reads the design, and the list fills in when that stage ends. A design that was looked at is not read again until it changes.

How the app sees a face. It traces the stone from straight above, and again while the stone is rocked by up to 6° in two directions, on a fine grid of points fixed to the stone. Each point is one of: bright (the light returns to the viewer), the viewer's reflection (the light returns from where the viewer's own head is), dark, or not on the stone. Three rings, thirds of the way out from the center, split the face into the *center*, the *mid* ring and the *rim*. All of it is rated under the *grading tray*, whatever the picture's lighting is.

The weaknesses are plain sentences. The app can say:

- **Viewer's reflection, in the center or over the stone.** "About a quarter of the center mirrors the viewer, so it goes dark when you look straight down." / "About 88 % of the stone mirrors the viewer, so it goes dark when you look straight down." The center is named when it stands out from the rest; the whole stone is named when at least half of the face mirrors the viewer. The share is worded as a fraction where it is near one.
- **One-note center.** "The center returns light from one direction only. It is bright, but there is little contrast between its facets."
- **Static center, or static stone.** "The center changes little when the stone is rocked." / "The stone changes little when it is rocked."
- **Coarse center.** "The center shows a few large reflections where the rest of the stone shows many small ones."
- **Window at a small tilt.** "Tilted by 10°, about 18 % of the stone becomes a window." The table-up reading must be below 15 %, and at least one of the readings at 5°, 10° or 15° must be 16 % or higher. The 20° reading is shown for reference.
- **Dark pocket.** "A patch near the rim stays dark however the stone is rocked."
- **Low contrast.** "Light and dark are spread evenly; the pattern has little contrast."
- **Weak fire.** "Little colored fire for this material."
- **Weak sparkle.** "Few facets switch on and off when the stone moves."
- **Yield or depth.** "The stone keeps 21 % of the preform." / "Depth is 73 % of the width."
- **Cuttability.** "Some facets are hard to cut. The Checks name them."
- **Dark center.** This one is for colored, absorbing materials. "The center is darker than the rim because the light travels furthest there."

The sentences say what a weakness means. In the Advanced interface, hover a row to read the measured values.

Rows come in three kinds:

- **A weakness:** a dot in the note color (cyan: information, never the green, amber or red of the Checks), the sentence, and in some cases a link.
- **Show in Path-Traced**: only on the rows that have a layer in Optical Diagnostics (the viewer's reflection, a static center or stone, and weak sparkle). It shows the **Path-Traced** view of the picture and turns on Optical Diagnostics with the one matching layer, so you can see where on the stone the weakness is (Chapter 9, "Optical Diagnostics"). Where the gallery covers the picture, the picture shows alone under a bar, "Showing: ‹layer›", with **Back to Paths**. The Paths view stays as you left it.
- **A reading only:** a gray dot and a gray sentence, after the weaknesses, for what is reported and not judged (for example the depth of a stone with no preform, or the window at 20° of tilt). No link.

When nothing is found, the list says "No weakness found. Explore anyway to see what else this design could be."

## What May Change

In the Advanced interface, **WHAT MAY CHANGE** is a section of the Paths view (it can be folded; in a narrow window it starts folded and its heading says "all changes allowed" or what differs):

- **Add Facets** (on): culet facets, split tiers, star tiers and break facets.
- **Remove or Merge Tiers** (on): merged tiers and removed tiers.
- **Change the Table and Crown** (on): table size and crown height.
- **Keep the Outline** (on): the girdle outline stays as it is. Turn it off to let Paths try more or fewer girdle facets; such a path carries the badge **Outline changed**.
- **Keep Meet Points** (on): a path may not have more tiers without a meet point than your design has. Turn it off to see paths with a tier whose depth would be set by measurement; they are still badged.
- **Only the Pavilion** / **Only the Crown** (off): limit the run to one side of the stone.

### The Move Types

Paths builds its paths from twelve move types (the options that allow or forbid them are in the Advanced interface). Each one says what it needs before it is tried:

| Move type | What it does |
|---|---|
| **Culet facets** | New facets on the pavilion near the culet, cut to a meet point after the last pavilion tier. |
| **Split tier** | One pavilion tier becomes two narrower tiers, turned apart by one to three index teeth; both keep the meet of the original. |
| **Table size** | A smaller or a larger table. The crown tiers turn about their girdle edge until the table meets a real corner. |
| **Star tier** | A tier between the table and the lowest crown tier, added or re-angled. |
| **Crown angles** | All crown angles raised or lowered together. Angles only. |
| **Pavilion angles** | All pavilion angles raised or lowered together. A pavilion just under the critical angle is raised clear of it. Angles only. |
| **Break facets** | A tier between the girdle and the main facets, on the crown or the pavilion side, cut to a corner on the girdle line so the girdle stays level. |
| **Girdle facets** | More or fewer girdle flats. Only with **Keep the Outline** off. |
| **Merged tiers** | Two neighboring tiers of one side, close in angle and on interleaving index sets, become one tier. |
| **Removed tier** | A tier whose facets are tiny, or whose removal changes the figures by almost nothing. |
| **Tier pair** | The angles of one crown tier and one pavilion tier turn together. |
| **Index turn** | A tier's index set turns by one or two teeth, its mirrored pair kept. |

Which move types are tried depends on the weaknesses found. Every run also includes the angle-only ones (crown angles, pavilion angles and tier pair) as controls, because they are cheap and show what angles alone can do. A control is shown only if nothing else gained; then it carries the tag **Angles only**.

New tiers never get a free depth. Every new facet is cut to a corner that the stone cut so far offers, found by the same meet walk that the cutting sheet uses (Chapter 36), so the depth follows the facets when angles change. A new pavilion facet is always at least 2° above the critical angle of the material.

## How Far to Look

**HOW FAR TO LOOK** has three tiles:

- **Quick**: a short run. It tries the most promising move types, one move per path, and does not refine what it finds.
- **Standard** (the default): paths of up to three moves. Each promising design is refined a little, as Optimize would, and the best designs of a step are carried on and tried again.
- **Thorough**: paths of up to five moves, with more tries and more refinement.

Each tile says how many designs it tries, and under the tiles the estimate reads, for example, "About 1250 designs tried, about 5 minutes on this computer." Before this computer has measured a run, the line says "The time is shown once a run has measured this computer." after the count. The time comes from the speed of your last run on this machine, as the Optimize estimate does.

**Rate Tilt Over** (Advanced) has two choices: **±30°** (the default) and **±90° (all tilts)**. Paths rates the tilt part of each path over the range you choose. Its hint: "±30° rates the stone as it is worn and looked at. ±90° also counts the views from the side and from below, as Optimize does, and takes longer." The estimate follows the choice. In the Simple interface the row is hidden; when it stands at ±90° the tab says that a hidden option is in use. Paths names the figure it rates "Rated tilt, to ±30°" (or "to ±90°"), and never calls it "Tilt average", which is the figure of your own Tilt Average Range preference (Chapter 17); see "The Detail Page".

The Advanced interface also has a folded run card: the number of paths to show (3 to 10), seeds per move, refine steps, **Steps** and a seed. **Steps** (1 to 5) is how many moves a path may chain; its tooltip reads "How many moves a path may chain, 1 to 5. Each step builds on the one before." Steps is part of the estimate under the tiles: more steps, longer time. The other numbers of the card are not. The same design, settings and seed give the same paths.

## Paths of Several Steps

A path of Standard or Thorough size may chain several moves, each one built on the design the step before it left. Each step is a design you can cut, and the rules below keep a long chain honest:

- *Every step is scored against your design*, not against the step before. A path is never good only because it improved on its own earlier step.
- **A dip is allowed on the way.** A step may score lower than the one before while more steps remain, within a small allowance, if a later step makes up for it. A path never ends in a dip below your design.
- **Every step after the first must add a clear gain.** If it does not, the shorter path is shown instead.
- *The cut checks of every step hold against your design too*, so a chain cannot drift. A girdle thinned a little at each step, for example, is caught by the step that crosses the limit.
- *At most two paths start with the same kind of move*, so the gallery does not fill with variations of one idea.
- *Explore Further still starts a new run* from a path, as deep as its run size says (see below).

The allowance and the size of the clear gain are start values that may change, so this chapter gives no numbers for them.

## Running and Stopping

Click **Explore Paths**. The run goes through these stages, shown in the run line: "Looking at your design", "Trying moves: 86 of 240", "Refining 7 of 24: Culet facets", "Scoring 5 of 24" (or "Scoring on Render Server: 5 of 24"), "Choosing paths". The totals are the run's own numbers.

A run of several steps puts a prefix before every stage but "Choosing paths": "Step 2 of 3: Trying moves: 86 of 576". The bar starts again for each design and each stage.

- While a run is active, *What May Change* and *How Far to Look* fold to one line each, so the run controls stand right under *What the App Sees*.
- When the gallery is open in the main window, *its header* carries the run line, the bar and **Cancel**, and the inspector shows only the disabled **Explore Paths** button and the line "Exploring. Progress and Cancel are above the cards." When the gallery is closed or popped out, the inspector shows the bar, the stage text and **Cancel** itself.
- The "Your design now" tile and the weakness list appear when the first stage ends. The path cards appear together at the end, because only then is it known which designs are paths. They show with a quick picture first; the traced pictures follow one by one and are not part of the run's progress.
- **Cancel** keeps what is finished: every design that was fully scored is offered, and the result is marked **Stopped early**. A cancel during a tilt trace waits for that trace to end.
- The result of the last run is kept for the session. Opening the Paths view again on an unchanged design shows it at once. When the design changes, the cards stay and are marked **Stale: Design Changed**. **Apply** and **Explore Further** wait until you undo the change or explore again.
- **Undo.** The cards are current again when you undo the change. **Explore Again** with the same design and the same options shows the kept result at once.

## The Gallery

When a run has finished, the gallery shows one card for each path, after a first tile, **Your design now**, which has the same layout without actions. The gallery opens by itself when a run starts, in every window size. **Close** closes it, and the link **Gallery** in the Paths view opens it again. Where it sits depends on the window:

- **A narrow window:** the gallery covers the picture and the side panel, in one column. **Close** returns to the usual layout.
- **A wide window:** the gallery fills the place of the picture, one or more columns.
- **A very wide window:** the picture stays on the left and shows the previewed path; the gallery takes the rest.

Its header has the title **Design Paths** (with the breadcrumb when you explore further), **Pop Out** and **Close**, and a summary line such as "8 paths · Standard run · figures under the grading tray". The number of paths is an upper limit, not a target: it starts at eight, the **Paths to Show** control of the run card (Advanced interface) allows 3 to 10, and a run that finds three good paths shows three.

### A Card

A card has, from the top: the title (the kind of change, for example "Culet facets"; for a path of several steps the moves joined, for example *Culet facets, then smaller table*), the line that starts with *Addresses:* (the weakness it is about, for example "viewer's reflection in the center"), two pictures, one sentence, the cutting status, the badges, the figure chips and the actions.

- *The pictures* show the design face-up and tilted 10°, toward the direction in which the path differs most from your design. Hover the tilted picture and it shows your own design at the same pose, labeled "Your design, rocked 10°". A picture that is still a quick drawing carries a small tag, "Tracing...", until this computer has drawn the traced one. "Picture unavailable" means that the traced one could not be made; the quick drawing stays. The pictures use your current lighting, taken when the run started, so every card compares fairly. The footer says so: "Pictures use your current light. Figures are rated under the grading tray." If the lighting changes, **Refresh Pictures** draws them again; the figures are not touched. The same button appears when the pictures could not be made at all, and tries again.
- *The sentence* says what changes, the main effect and the largest cost, built from parts, for example: *Adds 10 culet facets at 38.5°: the center now flashes when the stone is rocked; brilliance −7 points.* When nothing else changes beyond the noise, it says "nothing else changes much". For a path of several steps it starts with the steps instead: *3 steps: culet facets, smaller table, deeper pavilion: ...*, then the effect and the cost of the whole path.
- *The cutting status* is a line in words (*Cuts to meet points; the girdle stays level.*), with **More** at its right end in the Advanced interface.
- **Badges:** always from what the checked design really is:
  - **Meet-point**: every tier of the path has a meet point on the stone as cut. The word appears only when this is true.
  - **‹N› tiers without a meet point**: otherwise. The tooltip names each tier and says what that means on the sheet: its depth is set by measurement. The badge is amber, and the card adds "This path needs one depth set by measurement." when your own design had a meet point for every tier.
  - **Table set by size**: the table's depth comes from its size, not from a corner.
  - **Girdle level** or **Girdle not level**.
  - **Outline changed**: the girdle tiers or their depths differ from your design.
  - **+‹N› facets**, **−‹N› facets**, **+‹N› tier**: the counts against your design.
  - **‹N› steps** (for example *3 steps*): a path of more than one step.
  - **Smallest facet ‹size› mm**: for example "Smallest facet 0.41 mm", when a girdle width is set (**Girdle Width (mm)** on the Preform tab); amber when the smallest facet is close to the polishing limit.
- **Chips:** at most four, each a figure the path was chosen by, with its change against your design: the target figure, table-up brilliance, the rated tilt brilliance ("Rated tilt, to ±30°") and the largest cost. A better change is green, a worse one red, and "same" gray (inside the noise).
- *The selected card* has the selected-row border; Up and Down in the Paths view's list move the selection and scroll the gallery. *The previewed card* is filled and tagged **In the view**.

Cards are shown by the weakness they address (the most severe first), then by gain, not in one global rank, so there is no rank number.

## The Detail Page

In the Advanced interface **More** opens a page for one path, inside the gallery. The head stays at the top: **‹ All Paths** (back to the grid at the same scroll position), the title, a counter such as "2 of 8", and the arrow buttons ‹ and › to step to the previous or next path (Up and Down in the Paths view do the same). In a large gallery the head also holds the card's pictures, the sentence, the badges and the actions; in a small one only the title and the actions stay in the head, and the sentence, the badges and the pictures are the first block of the page.

The body has up to five sections that fold. For a path of two or more steps the first is **STEPS**; the others are always there.

1. **STEPS**: one row per step, with its number, its move, and the chips of what that step changed against the step before (the first step against your design). In the Advanced interface every row but the last has **Apply up to Here**; the last row reads "This path". The section's note reads "Each step is a design you can cut. A step may look worse before a later one makes up for it."
2. **FIGURES**: your design, the path and the change for every figure, in groups:
   - **Table up**, and **Rocked**, whose line says "Pattern rows are rated table up and rocked under the grading tray."
   - **Window at small tilts**: the windowing at 5°, 10°, 15° and 20° of tilt.
   - **Rated tilt, to ±‹N›°** (30 unless you chose ±90° under **Rate Tilt Over**), with the line "What this run rated the paths on." This is the figure the paths were chosen by.
   - **Tilt average to ±‹N›°** (90 unless you narrowed your Tilt Average Range), with the line "Your Tilt Average Range in Preferences. Not used to rate the paths." This is the average over the range of the **Tilt Average Range** preference (Chapter 17). If the app has not traced that range yet, the group reads "Measuring..." and fills in a moment later (this does not change the order of the paths). When the two ranges are the same, only the first group is shown and its line reads "What this run rated the paths on. Your Tilt Average Range is the same."
   - **Stone**: the proportions, the facet and tier counts, the smallest facet and the carat weight when a size is set.

   A change at or below its threshold reads **same** (tooltip: "Within the noise threshold, about the same."). The table-up and tilt rows use the bands in Chapter 14. Rocked pattern rows use 29.1 in the figure's displayed units, including degrees for direction spread. The proportions of the stone use 0.2 points. Percentages, the yield included, change in points. Facets change in counts.
3. **BY REGION**: center, mid and rim as stacked bars (bright, viewer's reflection, dark): the upper bar is your design, the lower bar the path.
4. **ROCK MAPS**: a map of the face for your design and one for the path, side by side, with a choice **Static When Rocked | Viewer's Reflection**. A cell is filled where the stone is static when rocked (the same lit or dark state in every pose), or where it shows the viewer's reflection table up. The thin rings mark the center, mid and rim.
5. **WHAT CHANGES ON THE SHEET**: the tier rows that are new, changed or removed, in cutting order, each with a small tag (**New**, **Changed**, **Removed**) and the meet text it will print on the cutting sheet.

## Preview, Compare, Apply and Undo

Each card has three buttons:

- **Preview** shows the path on the stone in place of your design, in the **Solid** view and in the **Diagram**. It is a toggle; one path is previewed at a time, and the button then reads **Previewing**. In a traced view, pressing it switches to the **Solid** view. Where the gallery hides the picture (a narrow or a wide window), Preview shows the picture alone under a bar, "Previewing: ‹title›", with **Back to Paths** and **Apply**. Back to Paths returns to the gallery at its scroll position, and the preview stays on.

  You can turn the stone, click its facets, move the **Cut To** slider and solve while a preview is on. The **Path-Traced** and **Ray-Traced** views keep showing your own design; the path is back when you return to **Solid** or the **Diagram**. The preview ends when you press **Previewing** or **Close**, preview something else, change or undo the design, start a slice, or show a library design or a render job. Starting a new run, returning to the first result from the breadcrumb, or dismissing the previewed card ends it too.
- **Compare...** opens the Compare window (Chapter 14) with your design and the path. It is view-only there; Apply stays on the card.
- **Apply** changes the design. The design as it was is kept first as the trial **Before Design Paths**, the path is applied as *one undo step* (the Steps list reads Apply Design Path "Culet facets"), and the new design is kept as the trial **Design Path** (Chapter 18). One **Undo** puts your design back whole. Apply is grayed out while the design differs from the one of the run; undo the change or run Paths again.
- **Apply up to Here** (Advanced interface, in the STEPS section of the detail page) applies the design after that step instead of the whole path. It is one undo step, with the same trials as Apply, and the Steps list names the chain up to there. The last row is the whole path and uses Apply.

After Apply, treat the design as after any edit: **Solve** again and read the Checks.

## Save as Variant, Keep as Trial, Explore Further and Dismiss

The ··· menu of a card holds these entries. The Advanced interface has all of them; the Simple interface has only the last two, because it shows no Variants and no Trials:

- **Save as Variant...** keeps the path as a named variant in your library (Chapter 18), without applying it. A path leaves the session only this way, or by being applied and saved. Nothing is written to your library otherwise.
- **Keep as Trial** adds the path to the Trials list (Chapter 18).
- **Explore Further** starts a new run whose base is the path's design. The weaknesses of the new run are those of the chosen path, shown at once. The second-level cards are titled by the chain (*Culet facets, then smaller table*) and the gallery's breadcrumb reads, for example, *Start ▸ Culet facets*; click the first part to return to the first result. Each level is an ordinary run, and the depth is not limited. On such a level the first tile, the maps and the figures compare with "The path before", not with your design.
- **Dismiss** removes the card from this result. **Show dismissed (‹N›)** at the end of the grid brings them back. Dismissing changes nothing else.

## What Was Tried

The last item of the gallery says in one line what the run did. It gives the number of move types and of designs tried, and then what became of the designs, for example:

- "31 could not be cut to meet points": these failed a cutting check, for example no meet point, a girdle that is no longer level or a facet too small to polish.
- "9 too sensitive to cutting error": these lost most of their gain when their angles were moved by a few tenths of a degree, so they would not survive a real cut.
- "4 same as an earlier design": only in a run of several steps. A design that an earlier step had already reached is not tried again.
- "162 other designs without a path": the rest. They were no improvement on your design, too much like a path that is shown, more than the number of paths to show, or not scored completely.
- "8 shown"

The parts always add up to the designs tried. A part that is zero is left out, except the last.

In the Advanced interface a fold lists each move type with its count, and the move types that were not tried with the reason (*Girdle facets: not tried, Keep the Outline is on*).

A short or empty result says so in a box above the cards:

- "One path found." or "Two paths found.", and then, for example, "The other 9 of the 11 move types tried yielded no paths." After a run that you stopped it says "The run was stopped before every move type was finished." instead.
- "No path found."
- "No path found. No move type could make a design from this one with these options."
- "No path found. The run was stopped before any design was tried." or "No path found before the run was stopped.", when you pressed **Cancel**.

When meet points held a move type back (none of its designs could be cut to a meet point), the item adds a sentence and a link: *Culet facets and break facets found no meet point.* **Explore Again Without Meet Points**. The link turns **Keep Meet Points** off and starts a new run; the paths it adds carry the amber badge. The sentence also shows in the Simple interface.

## Scoring on a Render Server

When a render server is set and connected (Chapter 10), the final scoring of the finalists (the figures by region and the tilt profile of a design that is already solved) runs on it. The searching, the solving and the card pictures stay on this computer. There is no setting for this.

The final scoring of one run happens in one place, entirely on the server or entirely on this computer, because figures from two computers can differ in the last digit and the choice of paths must not depend on which request was faster. A request that fails is sent once more. If that does not help, or the server gives no answer for about 20 minutes, the whole final stage is scored again on this computer. **Cancel** works at once in the meantime. The sentence "Render Server could not score the paths. Scored on this computer." stands above the bar until the run ends, and the count starts again at 0. The Advanced footer shows **Scored on Render Server** when the server scored the run. A server running a different release is refused at the handshake, as for every remote render (Chapter 10), so Paths scores here.

## The Pop-Out Window

**Pop Out** moves the gallery into a window of its own, titled **Design Paths**, and the picture is shown again in the main window. **Dock**, or closing the window, brings the gallery back. The window can be as narrow as one column. The selection, the preview and the run are the same in both places; a preview started in the window shows in the main picture, labeled *Preview: Culet facets*. The window keeps its own run line, so the inspector never shows a second one.

## Simple and Advanced

| | Simple | Advanced |
|---|---|---|
| Entry | The button **Explore Paths...** under **Optimize** | The segment **Search \| Tune \| Paths** |
| Options | The three run-size tiles | **WHAT MAY CHANGE**, **Rate Tilt Over**, the run card |
| Card | Pictures, sentence, badges, four chips, Preview, Compare, Apply | The same, plus **More**, which opens the detail page |
| Card menu | **Explore Further**, **Dismiss** | The same, plus **Save as Variant...** and **Keep as Trial** |
| Way back | **‹ Back to Optimize** | The segment |
| Weakness rows | Sentences | Sentences, and the measured values in a tooltip |
| Aim For | The **Lively** tile | The **Lively** tile and its weight in Custom |

When a hidden option is not at its default, the Paths view says "Some advanced settings are in use. Switch to Advanced to see them."

## What Paths Does Not Do

- **It never changes your design until you click Apply.** Previews, compare and the detail page are views.
- **It keeps the outline.** It changes it only when **Keep the Outline** (Advanced interface) is off.
- **It tries no concave facets.** It changes none. A design with concave tiers can be explored; its concave tiers are carried unchanged, and every path is checked with them.
- **It tries no other gear, no other symmetry and no other material.** Retarget (Chapter 35) changes the material.
- **It rates under the grading tray.** Your lighting does not enter the figures. Only the pictures use your lighting.
- **It does not see inclusions, surface finish or play-of-color.** Like the other figures, the paths describe a clear, polished stone (Chapter 5, "What the Figures Ignore").
- **It does not run in the Android app.** The desktop program and the web app have it.
- **It does not write to your library.** A path stays in the session unless you save it as a variant or apply it and save the design.

## Next Steps

The guided way to try Paths is the lesson **Explore Paths** in the section **Improving a Design** of the tutorials (Chapter 22). Chapter 8 for Optimize and the **Lively** aim, which uses the same pattern figures inside the search; Chapter 34 for the manual commands that add culet facets and break facets and split and merge tiers; Chapter 14 for Compare, whose table shows the pattern rows; Chapter 18 for Trials and variants; Chapter 9 for the Optical Diagnostics layers.
