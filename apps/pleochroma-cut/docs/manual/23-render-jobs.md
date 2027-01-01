# 23. Render Jobs

## What You Will Do

Collect still pictures and tilt videos as render jobs, then let the program render them one after another while you keep working, or overnight. You can pause, resume, restart, reorder and cancel jobs at any time, edit a waiting job, change its material or copy it to other materials, and load a job's view back onto the picture of the Design place. You can also export the jobs as a script and render them on another computer with the command-line tool.

## Adding a Job

You can add a job from two places:

- the export dialog (Chapter 9): set everything as you would for an export, then press **Add to Queue** instead of **Start Export**;
- the **Export Tilt Video** section of the Tilt Performance dialog (Chapter 14): press **Add to Queue** instead of **Start Video Export**.

**Add to Queue** sits next to the button that renders at once. The two do not replace each other. **Start Export** and **Start Video Export** still render immediately. **Add to Queue** saves a render job and renders nothing yet. A message tells you how many jobs were added and where to start them.

### What a Job Keeps

A job keeps the renderer and the Path-Traced sample count or the Ray-Traced Smoothing and Fire settings. Ray-Traced stills and tilt-video frames trace rays at fixed places in every pixel and finish without denoising. This computer and a coordinator both use the renderer the job holds. Changing the view or an output setting later does not change the job.

It also keeps the stone as the picture showed it: its color zones (Chapter 29), a turned HDR map, a stone moved within the picture or standing in a Stone Pose (Chapter 2), the Stone Shadow and the Tray Reflection. A tilt video never carries a pose.

A job file made with **Export Script...** holds all of this. A `pleochroma-cli` that cannot draw something the job holds refuses the job with a message instead of leaving it out. Use the command-line tool of the same release as the program.

The shadow requires a studio light and a backdrop. HDR maps, As Lit, the Grading tray
and "Contrast View (ASET-Style)" cannot use it. A tilt video draws it only when its own
**Stone Shadow** switch was on when the job was added (Chapter 14). The renderer builds a Final
quality map before the first sample. The Tray Reflection has the same scope and
works together with the shadow. In the app its row dims with the Stone Shadow row's notes
("not with HDR", "needs a backdrop", "not with this light"); a job
or worker that cannot serve it says "Tray reflection needs a studio light with a
backdrop." A tilt video draws it only when its own **Tray Reflection** switch was on when the
job was added.

The Grading tray and the Contrast view take neither option. A stored job that holds one of them under either renders
without it: the app names the job and what was switched off when it starts, changes, copies or
exports the job, the command line says it before it renders, and a coordinator adds it to the
finished job's note.

A job keeps a frozen copy of everything it needs: the finished stone, its width and material effects, the material and its color (the preview material, if you were previewing one), the lighting, the camera, the size, the samples and the other export settings. If you change the design afterwards, the job still renders what you saw when you added it.

The job does not freeze the coordinator: it uses the one that is set up in **File > Remote Rendering...** when it runs (see "Limitations"). The job does remember your choices about where to render: local only, local and remote, or remote only, and the transfer.

A tilt video has the same **Compute** pills as a still picture. **Remote Only** keeps this computer free: the video's frames are drawn entirely by the coordinator, and this computer only receives and saves them and encodes the video, using almost no CPU or GPU. If the coordinator is missing, or fails 5 times in a row, the job fails with a message instead of drawing the frames here; resume it once the coordinator is back and it continues with its first missing frame. On the command line, `pleochroma-cli tilt-video` takes the same choice from the job file, or from `--compute local`, `remote` or `both`.

### One Job per Picture

With saved lighting ticked under **Also Render With Saved Lighting** (Advanced interface), each picture becomes its own job: one for the current view and one for every ticked lighting.

### File Names

The file name is worked out when you add the job, from the folder and the name template of the export dialog. If a file with that name exists by the time the job runs, or another job already uses the name, ` (2)` is added to the name (` (3)` and so on when that is taken too). A picture is never written over an existing file, and a picture and its optical legend are claimed together, so the legend gets the same number as its picture (`stone (2).png` and `stone (2).optical.txt`). A date or time in the template is the date and time of **Add to Queue**, not of the render.

## The Render Jobs Window

![The Render Jobs window with two queued pictures.](../../../../assets/render_jobs.png)

Open it in one of three ways:

- **File > Render Jobs...**;
- **Render Jobs...** in the **Export** menu on the picture's toolbar;
- the **Jobs** button at the top of the main window. It is there while a job is waiting, running or paused, and while a started queue is running. It reads, for example, `Jobs: 3 waiting`, `Jobs: 1 paused`, or `Rendering 2 of 5 · 42%` with a thin progress bar while a job renders. Click it to open the window.

Each row shows the job's number, its name, what it renders, then its progress. A job gets its number when it is added and keeps it; a number is not given again after its job is deleted. The dialogs, the messages and the banner of **Load Job View** use the same number. The jobs render in the order of the list, not of their numbers. A long name is cut short in the row; hover it to read the whole name. Two badges name the job's compute (**Local Only**, **Remote Only** or **Local + Remote**) and its state. The states are **Queued**, **Running**, **Paused**, **Done**, **Failed** and **Cancelled**. The kind line of a Ray-Traced job ends with "Ray-Traced". The list is kept in your library, so the jobs are still there the next time you start the program. The window has a round **?** button that opens this chapter, and **Close**. Closing the window does not stop a job that is rendering.

### Compute for Many Jobs at Once

The **Compute** button at the top of the window opens a menu captioned "Compute for waiting, paused and failed jobs". Choose **Local Only**, **Remote Only** or **Local + Remote** and every waiting, paused and failed job takes that choice. For example, send the whole queue to the coordinator before you leave for the night.

- Only the compute choice is stored. No job changes its state: a failed job stays failed until you resume it, and a job that is rendering is left alone.
- **Remote Only** and **Local + Remote** are dimmed while no coordinator is set up (**File > Remote Rendering...**).
- A message tells you what happened, for example `5 jobs set to Local + Remote; 1 job had started.` A job that another window uses, or that changed meanwhile, is counted separately and keeps what it had; a job that cannot be changed is named with the reason.
- On a narrow window the queue status beside the button is cut short; hover it for the whole text.


## Starting and Pausing the Queue

**Start Queue** renders the waiting jobs from the top of the list down, one job at a time. While the queue runs, the button reads **Pause Queue**. It stops the job that is rendering and keeps the rest waiting.

**Stop After This Job**, next to it while a job renders, lets the running job finish and then stops the queue; the rest keep waiting. Click it again (it then reads **Keep Queue Going**) to let the queue go on after all.

The queue never starts by itself, not even when the program starts. When the last waiting job is done, the queue stops and the program says so.

Only one export runs at a time, whether it is a queue job or a still picture or a tilt video started from its own dialog. While a still picture or video from a dialog is rendering, **Start Queue** is grayed out; while a queue job renders, the Export button and **Start Video Export** are grayed out. Each says why in its hover note. A dialog export can be sent to the background (**Run in Background**) and shows as a chip in the header; click the chip to open its dialog again (Chapter 14). **Add to Queue** is always available. The rule holds for each window. Each job is held by one window while it renders; another window sees it as "Another Pleochroma window is rendering this job" and cannot start it.

A row shows at most three buttons and a **...** menu button, so it fits a small window. The buttons depend on the job's state:

| Job state | On the row |
|---|---|
| Queued | Pause, Edit..., menu |
| Paused or Failed | Resume, Edit..., menu |
| Done | Show, Edit..., menu |
| Cancelled | Restart, Edit..., menu |
| Running | Pause, Cancel, menu (a running job cannot be edited) |

The **...** menu opens below its button, or above it when there is no room, and scrolls when the window is very small. It has three groups, and an item appears only when it makes sense for the job's state. The button already on the row is not repeated in the menu.

| Item | What it does |
|---|---|
| Run Next | Moves the job to the top, so it is the next one to render. It does not interrupt the job that is rendering. |
| Move Up / Move Down | Moves the job one place. |
| Duplicate | Adds a copy of the job, right after it, with its own file name. |
| Copy to Materials... | Copies the job to other materials (see below). |
| Load Job View | Shows the job's view on the picture of the Design place (see below). |
| Restart | Renders the job again from the beginning. |
| Cancel | Stops the job for good. Restart can still bring it back. |
| Delete | Removes the job from the list. Files it already wrote stay on disk. An empty folder that was made for a video that never rendered goes with its job. |

The row buttons do this:

| Button | What it does |
|---|---|
| Pause | Stops this job. The queue goes on with the next one. |
| Resume | Puts a paused or failed job back in line. A tilt video goes on with its first missing frame. |
| Restart | Renders the job again from the beginning. |
| Cancel | Stops the job for good. Restart can still bring it back. Cancel is final: Pause Queue or closing the program afterwards does not turn the job into a paused one. |
| Show | Opens the folder with the finished file. |
| Edit... | Opens the Edit Render Job dialog (see below). |

A running job's menu holds **Duplicate**, **Copy to Materials...** and **Load Job View**.

Two more buttons sit at the top of the window.

| Button | What it does |
|---|---|
| Clear Finished | Removes every Done and Cancelled job from the list. Files stay on disk. |
| Export Script... | Opens the script section at the foot of the window (see below). |

**Delete** and **Clear Finished** never delete pictures, videos or frames. An empty folder that was made for a video that never rendered goes with its job.

## What Pausing Keeps

Pausing works frame by frame.

- A still picture starts again from the beginning when you resume it. The picture is rendered as a whole, so nothing is kept.
- A tilt video keeps every frame it finished. When you resume it, it continues with the first missing frame, in the same folder. The video file is made once all frames are there.

A paused video keeps its frames on disk until it is finished or you delete the folder. At large sizes this can be many gigabytes.

**Restart** throws the finished frames of a video away and starts at frame one.

### Closing the Program While a Job Renders

If you close the program while a job renders, the program asks first, in the same dialog it uses for unsaved work. If you go on, the job stops and waits as **Paused**. A tilt video keeps its finished frames. The queue is stopped, so nothing starts by itself when you open the program again.

If the program stops without asking (a crash or a power cut), the job is found as **Paused** the next time the program starts, with a note on its row that the program closed while it was rendering. At most one frame is rendered twice. When another Pleochroma window stops without asking, this one notices within a few seconds and lists its job as Paused.

## Editing a Job

Press **Edit...** on a row to open **Edit Render Job**. It shows the job's own settings, not the live view and not the export dialog's settings, and it never changes those. Every control is shown in the Simple interface too. The body scrolls between a fixed header, which names the job and its state, and a fixed footer. Return does nothing in this dialog.

### What You Can Change

For a still picture:

- **Compute**: Local Only, Remote Only or Local + Remote, and the transfer. While no coordinator is set up, the two remote choices are dimmed and a line says what the job's choice means.
- **Output Size**: 1080p, 4K or Custom. For a job made from a product-shot preset, a different aspect shows "The stone was framed for the old aspect. Load Job View to frame it again."
- **Samples per Pixel**, **Max Ray Bounces** and **Color Space**. A value that is not on the dialog's ladder (a job from the command line, for example) shows as "from job" until you change it.
- For a Ray-Traced job, **Anti-Aliasing** sets how many rays are traced at fixed places in every pixel. **Fire** is saved with the job too.
- The output folder, **File Name** (**Video Name** for a tilt video) and **Label**.
- **Rename from Template** works the file name out again from the export dialog's name template and the job's own details. It is a button; a name is never changed by itself.
- **Locate HDR Map...**, when the job's HDR map is missing. A new file is accepted only when it is the same map.
- **Material** (see below).

The renderer is not editable. The **Renderer** row names it, says "fixed for this job" and gives the hint "To change it: Load Job View, switch the renderer, then Update Job from This View."

A tilt video can change compute, transfer, samples, frame rate, whether the PNG frames are kept, the video name, output folder and label, and also its size, sweep, axes, overlay and material. The frame folder is the output folder plus the video name, so a new folder or a new video name moves it and the video renders from the start; the frames already finished stay in the old folder. A new size, sweep, axes or overlay renders the video from the start too. When the overlay is on and the material or the axes change, the dialog measures the tilt curves of the job's stone again; the footer says "Measuring the tilt curves of this job's stone..." and **Save Changes** waits until it is done. Changing anything else leaves the curves as they are; a job whose curves are out of date measures them when it renders.

### The Buttons

- **Save Changes** stores the edit in the job.
- **Save as New Job** leaves the job as it is and adds the edited version as a new job, with its own file name.
- **Cancel** closes the dialog and changes nothing.

A line above the buttons always says what **Save Changes** will do, and names the first changed setting that changes the picture. For example:

| Case | The line |
|---|---|
| Queued job | "Waiting job: Save changes it in place." |
| Paused tilt video, nothing edited | "Paused job: Save keeps its finished frames unless the picture changes." |
| Paused tilt video, the size changed | "Paused job: the size changed, so it renders from the start." |
| Failed job, new compute, transfer or HDR map | "Failed job: Save puts it back in the queue." |
| Done job, new label or name | "Done job: a new label or name keeps it done." |
| Done job, new compute | "Done job: Save asks whether to render it again." |
| Done job, the picture changes | "Done job: Save puts it back in the queue and renders it again. The old file stays on disk." |
| Done tilt video, the picture changes | "Done job: Save puts it back in the queue and renders it again. The old video stays on disk, PNG frames kept with it are deleted." |
| Tilt video, new samples | "Changing the samples renders the 36 finished frames again." |
| Tilt video, new folder or video name | "The folder changed, so the video renders from the start. Its finished frames stay in the old folder." |
| Cancelled job, new label or name | "Cancelled job: a new label or name keeps it cancelled." |

The numbers in the lines are the real counts.

The line **Saves to** names the file or folder the job will write. When that name is taken at the moment you save, ` (2)` is added and the message says so.

If the job was edited elsewhere while the dialog was open, nothing is saved and the dialog says "This job changed while you were editing; nothing was changed." **Load the Job Again** drops your edits and shows the job as it is now. **Save as New Job** still works. A job that only started or stopped meanwhile can be saved; when it rendered further and your change starts it over, the dialog says so first and saves at the second press.

### What Saving Does

A change that alters the picture is a change of size, samples, bounces, color space, taps, material, and for a video the sweep, axes or overlay. Changing only the label, the file name, the compute or the transfer does not alter it.

| Job when you save | Only label, name, compute or transfer changed | The picture changed |
|---|---|---|
| Queued | Saved in place. | Saved in place. |
| Paused | Saved; a video keeps its finished frames. | Saved; a video renders from the start, and its earlier frames are deleted when it does. |
| Failed | A new label or name only: saved, the job stays failed. A new compute, transfer or HDR map: the job goes back in the queue, a video keeps its frames (like **Resume**). | The job goes back in the queue and renders from the start. |
| Done or Cancelled | A new label or name only: saved, the state stays, nothing renders again. A new compute or transfer: the dialog asks "Render this job again?" with **Cancel** (back to the dialog), **Save Only** (stores the choice, the state stays) and **Render Again** (the job goes back in the queue and renders from the start). | The job goes back in the queue and renders from the start. The old result file stays on disk; the earlier PNG frames of a video are deleted when it renders. |
| Running | There is no **Edit...** button. A job that started while the dialog was open must be paused before it can be saved. | |

For a video, "name" in this table means the label only: the video name is part of the frame folder.

A few more rules:

- The saved job keeps its identity, so frames and the job's place in your library stay with it.
- A label you typed stays. A label the program worked out is worked out again after an edit.
- Every save checks the job and shows the problem in the dialog when there is one.
- A save never renames a file by itself. A new job (**Save as New Job**, **Duplicate**, a copy to another material) reserves its own file name, so it never overwrites another job's file or a file on disk.

## Changing the Material

The edit dialog has a **Material** row. Choosing another material changes the picture, so the Save rules above apply. The job's stone is drawn again in the new material:

- the stone's width is kept, converted for the new material;
- the edge rounding is kept;
- the haze and the crystal axes take the new material's own values;
- surface finish, abraded edges and the other effects of the design stay as they are;
- the color zones become those of the new material, or none;
- a Ray-Traced job keeps its effects as they are.

A material you made yourself that no longer exists is refused with a sentence that says so.

### Copy to Materials

**Copy to Materials...** in the row menu makes new jobs of one picture in several materials. The dialog has a search field and a checklist of materials; the job's own material is grayed and marked "this job". A line says what a copy keeps and resets, and a list shows the new jobs with their file names. Tick the materials and press **Copy**.

- Each ticked material becomes a new queued job, placed after the job you copied from. Its label is the source label plus " · Sapphire" (the material's name); when the label already ends in a material name, that name is replaced, not stacked.
- Each copy's file name is worked out again from the name template with its own material, for example `rb57_sapphire_4k.png`, so it never ends in a number.
- A tilt video can be copied too. Each copy gets its own frame folder, and, when the video has an overlay, its tilt curves are measured again, one copy after the other. The button reads "Measuring... 2 of 3"; **Cancel** stops before the next copy.
- When a copy cannot be made, the copies before it stay in the queue and lose their tick; the dialog keeps the others ticked and says why.

## Load Job View

**Load Job View** in the row menu, or **Load Job View...** in the command palette (Chapter 19), shows the job's own stone on the picture of the Design place with everything the job holds: the stone with its tiers and frosting, the material, exposure, backdrop, lighting, HDR map, camera, Stone Pose, the renderer and the bounces. Use it to look at a job again, or to prepare a new version of it. From the palette, the Render Jobs window opens with the header "Choose a job to load its view"; click a job, or press **Cancel** or Esc to leave the choice.

The window switches to the Design place to show the job's view, from whichever place you started, and the picture shows a traced view. While the job's view shows, the picture is view-only (no facet picking, drag handles, Slice, Pick Meet, Cut To slider or Diagram), and the Tiers tab lists the job's stone read-only. A job that cannot be read says so and leaves you where you were. While a tutorial step keeps the places locked, Load Job View is not available, in the row menu as in the palette, and says "Locked by the guide".

- Your design in the editor and the library selection are not touched, and no unsaved-changes question appears.
- Your own settings and lighting are not changed either; the view is only shown. A job whose HDR map is missing shows a note that names the file ("The HDR map ‹file› is missing."), and a job whose map changed says "The HDR map of this job changed since the job was added or could not be read. The view uses your current map." An exposure the slider cannot show is shown clamped, with a note.
- A banner at the top of the picture says "Showing the view of job 3" with the design name and material. For a tilt video, it adds "tilt video, shown face up".
- **Back to My View** (also in the palette) returns to your own view and lighting. Run from the Cutting Instructions or Files & Downloads place, the palette command shows the Design place first, so you see the view come back. The banner also ends by itself when you open a design, select a library row, edit the design, apply a saved lighting, or delete the job.
- Loading the view of a second job replaces the first.

**Update Job from This View** (also in the palette; run from another place, it shows the Design place first, so you see the view the job takes) stores the live view into the job: the job's own design and file settings stay, and the stone, camera, lighting, color, material effects and renderer become what you see now, at the job's size, with the bounces of the view. The material itself is changed with **Edit...** (see "Changing the Material"). It follows the Save rules above, because the picture changes. It is off while the job is rendering, with the reason "This job is rendering. Pause it first.", and it works only while the job's own view is the one on screen. If the job's HDR map is missing and the live view shows another one, the program asks first. For a tilt video it keeps the sweep, axes, frame rate and overlay. It measures the curves of the overlay again when the stone or its material changed.

This is also how to change a job's renderer: load its view, choose **Path-Traced** or **Ray-Traced**, then **Update Job from This View**. In the **Solid** view the job keeps its renderer.

## Exporting a Script

**Export Script...** writes the jobs that are not finished, in queue order, to a new folder. The section at the foot of the window has these choices:

| Choice | Meaning |
|---|---|
| Script Type: **Both**, **PowerShell (.ps1)**, **Shell (.sh)** | Which script files are written. |
| Render On: **This Computer**, **This Computer + Coordinator** or **Coordinator Only** | The script passes `--compute local`, `--compute both` or `--compute remote`, whatever each job chose. With one of the last two, a line under the choices shows the coordinator's address. Both are dimmed while no coordinator is set up. |
| **Put the Finished Pictures and Videos in the Script Folder** | Without it, each picture or video goes to the folder its job was added with. |

Press **Choose Folder and Export** and pick a folder. The program makes a new folder in it, named `render-jobs-` with the date and time, so nothing is ever overwritten. It holds:

```
render-jobs-2026-10-06-1403/
  run-render-jobs.ps1     the PowerShell script
  run-render-jobs.sh      the shell script
  jobs/                   one job file per job, and assets/ with any HDR maps
  renders/                the finished files, if you chose to put them there
```

The button is dimmed when no job is unfinished. Copy the whole folder to the computer that should render, then run:

- Windows: `powershell -ExecutionPolicy Bypass -File run-render-jobs.ps1`
- macOS and Linux: `sh run-render-jobs.sh`

The script runs `pleochroma-cli` once per job. If the tool is not on the PATH, set the environment variable `PLEOCHROMA_CLI` to its full path first. At the top of the script you can change the engines, the coordinator address and the certificate folder. A tilt video that stopped part way continues where it stopped when you run the script again.

## Running a Job File by Hand

The jobs of a script are job files (`*.job.json`). You can run one yourself:

```
pleochroma-cli render FILE.job.json
pleochroma-cli tilt-video FILE.job.json
```

`render` renders a still picture and `tilt-video` renders a tilt video. A job file of the other kind is refused. Both use the program's own render engine, so the picture is the one the program would have made.

| Option | Meaning |
|---|---|
| `--engine path` or `ray` | Override the frozen image renderer. Ray-Traced uses the job's sanitized AA options and the required format rule. |
| `--local cpu`, `gpu` or `cpu+gpu` | Which engines of this computer render. The default is `cpu+gpu`. Without GPU support in the build, everything renders on the processor and a note says so. |
| `--remote HOST:PORT` with `--cert-dir FOLDER` | Also use a coordinator. The two go together. |
| `--compute local`, `remote` or `both` | Replace the job's own choice. `remote` and `both` need `--remote`. |
| `--transfer full` or `final` | Replace the job's own transfer choice. |
| `--contribute-local` | With `--transfer final`: this computer renders a share too. |
| `--out FILE.png` | `render` only: write the picture somewhere else than the job says. |
| `--out-dir FOLDER` | `tilt-video` only: use another frame folder. |
| `--restart` | `tilt-video` only: start again from the first frame. Without it a video resumes. A video made with another estimator than the one this run uses is refused: run the way the video was made to resume it (the message says how), or use `--restart` to start again. |
| `--quiet` | No progress lines. Notes and errors are still printed. |
| `--material NAME` | Render the stone in another built-in material (any letter case), at the job's stone size. An unknown name is refused with the list of materials. |
| `--color-pattern NAME` | Render the stone in one of its material's typical color patterns (Chapter 29), built on the material's own color as the Color Pattern window builds it: `hexagonal-banding`, `watermelon`, `"Parti Color"` and so on. A Watermelon or Reverse Watermelon also turns the Crystal Axis through the table, as the app does. Not together with `--color-variant`. |
| `--color-variant KEY` | Render the job's material in one of its built-in color variants, at the job's stone size: the full key (`ruby.thai`) or the part after the dot (`thai`). An unknown key is refused, and the message lists the material's keys. |
| `--path-cache` | Shade the stone from stored light paths, a preview with approximate facet edges. It is used only together with `--persist-cache`; alone, the picture is drawn as without it and a note says so. This run renders with the branching estimator, which the stored paths need, and says so. |
| `--persist-cache` | Also keep the light paths on disk for later renders of the same view. It turns `--path-cache` on. For a tilt video it keeps those of every frame. |
| `--cache-dir FOLDER` | Keep the light paths in this folder instead of the program's own `render_cache` folder. |
| `--stone-pose TILT,TURN[,SPIN]` | `render` only: stand the stone on the tray in this pose, in degrees: TILT 0 to 180 (90 stands the table upright), TURN and SPIN 0 to 360 (a value outside the range is clamped or wrapped). `tilt-video` refuses it. A value that is not two or three numbers is refused with `--stone-pose takes TILT,TURN or TILT,TURN,SPIN in degrees`. |
| `--highlights whiten` or `keep-color` | How colors too bright for the screen are shown. `keep-color` (the default) keeps their hue and saturation and dims them; only light brighter than white turns white. `whiten` keeps their brightness and makes them paler, so a bright ruby can look pink. With a coordinator, `whiten` needs `--transfer full`. |

`--path-cache` does not combine with `--engine ray`. The options above win over what the job file says.

`--material`, `--color-pattern`, `--color-variant`, `--stone-pose` and `--highlights whiten` make a different picture than the job describes. The first three also drop the color zones of the job file. A tilt video run with any of them needs its own `--out-dir`: the folder of the plain run belongs to another job.

The tool prints one line on standard output: the path of the finished file (for a video, the MP4 or GIF, or the frame folder when no video could be made). Progress, notes and the line `wrote PATH` go to standard error.

| Exit code | Meaning |
|---|---|
| 0 | Done. |
| 1 | The command line is wrong, or the job file holds the other kind of job. |
| 2 | The job file cannot be used: it is not a job file, it was made by a newer Pleochroma, a value is invalid, an HDR map is missing or changed, or the frame folder belongs to another job. |
| 3 | A file could not be read or written. |
| 5 | The render failed or was stopped. |

## Same Picture, or Nearly the Same

Ray-Traced traces rays at fixed places in every pixel, so the ray locations repeat on each run. CPU
execution is deterministic on one target, and output from the GPU or a coordinator is checked against
the CPU tolerance. It can still differ slightly across devices or numerical targets;
the Monte Carlo noise discussion below applies to Path-Traced.

A render done only on the CPU, or only on the GPU of one computer, gives the same picture every time. A render that splits its work between the CPU and the GPU, or that uses a coordinator, is only the same statistically. Each run shares the samples out by measured speed, so a few samples land on a different engine, and the noise differs a little from run to run. Both pictures are equally correct.

## Limitations

- One export runs at a time in a window, whether it is a queue job or a picture or video from its own dialog. Add to Queue is always available. A job that another Pleochroma window is rendering stays with that window: your window shows "Another Pleochroma window is rendering this job" on its row and does not start it.
- The queue never starts by itself. After you open the program, press **Start Queue**.
- Jobs use the coordinator that is set up when they run, not the one of the time they were added. If there is none, a **Local + Remote** job renders on this computer with a note, and a **Remote Only** job fails with a message.
- An HDR map must stay where it was and stay unchanged until the job has rendered, or the job fails with a message saying so. Script export copies the maps for you.
- A paused still starts again from the beginning. A paused video keeps its frames and uses disk space until it is done.
- A date or time in a file name template is the time of **Add to Queue**.
- Deleting a job never deletes files.
- The command-line tool needs the same kind of computer as the program. Without a GPU build it renders on the processor.

## Next Steps

Chapter 9 explains every export setting, Chapter 10 sets up a coordinator, and Chapter 14 covers the tilt video. Chapter 12 lists what to do when a job fails.
