# 12. Troubleshooting and Limitations

## What You Will Do

This chapter is a quick-reference table of symptom, cause, and fix for the
problems you are most likely to run into, followed by a single consolidated
list of the app's current limitations gathered from earlier chapters into
one place.

## Solving Problems

| Symptom | Cause | Fix |
|---|---|---|
| Status strip reads `Not solved -- click Solve to compute masts and validate this design.` | The design is *stale*: some edit (a tier edit, Remove, Apply Preform, Undo/Redo, or loading in the first place) happened since the last Solve. This is normal, not an error. | Click **Solve** (Chapter 5). |
| `Crown has no anchor: set one of its tiers to Center Point, or give one a depth or a girdle thickness.` or the same for `Pavilion` | The crown or the pavilion has no anchor tier. Meet-point geometry alone can never fix a block's overall size. | Set **Meets** of one of that block's tiers to **Center** (a center point needs no number, Chapter 4), or give one tier a **Depth**, a **Girdle** or a **Table** value. Or choose **Add Anchor** in the **...** menu of one of that block's rows: it opens the Tier tab on that tier with **Scale** selected, and you type the value (Chapter 3). Then solve again. |
| `Girdle has no anchor: give a girdle tier a scale value or a girdle thickness.` | No girdle tier has an exact scale value or a girdle thickness. | Set **Meets** of a girdle tier to **Girdle** and type the thickness. Or choose **Add Anchor** in the **...** menu of a girdle row, type the scale value and press Enter (Chapter 3). Then solve again. |
| `crown and pavilion are both cut to a center point -- give one tier a girdle thickness, so the two halves have a distance` | Both the crown and the pavilion are placed by Center Point, and no tier states a girdle thickness. | Give one tier a girdle thickness in Meets (Girdle, in millimeters or in percent of the stone's width), then Solve again. |
| `a millimeter target needs a girdle width -- set Girdle Width (mm) on the Preform tab` | A tier holds a target in millimeters (Cut to Depth, or a Girdle or Table value in mm) and the design has no girdle width. | Set **Girdle Width (mm)** on the Preform tab's Yield group, or switch a Girdle or Table value to **%** (percent of the stone's width), which needs no girdle width (Chapter 34). A Cut to Depth value stays in millimeters. |
| "The planes meet in only 3 corners, so there is no solid to draw." | The facets bound no real stone, usually because two facets meet where they should not, or a recent edit gave a tier a wrong angle or meet. When the program can tell, the message goes on with *Check* and names the tiers. | Check the tiers it names first, or else the one you edited last, above all tiers that share an anchor or that another tier names in its Meets (Chapter 5). |
| "Tier 3 (P1) does not close the stone." | One or more facet planes never meet enough neighbors to close the stone in some direction; the message names the tiers. | Check the named tiers for a missing meet partner, or an angle too shallow or too steep to cross its neighbors (Chapter 5). |
| A tier's row ends in an amber triangle that says "Not solved yet" or "Needs an anchor" when you point at it | The design was edited since the last solve, or the tier's block has no anchor. | Solve the design. For a missing anchor see the rows above. If a single tier still does not resolve, check that its Meets names real facets (Chapter 4). |
| In the Advanced interface the Tier tab gives "Least-squares est." or "FAILED (untrusted)" as a tier's strategy | The solver could not work out that tier's depth from real geometry and fell back to an estimate or a placeholder. | Treat the design as not finished. Review the tier's Meets and its neighbors, then solve again (Chapter 8, "When a Tier's Strategy Cannot Be Trusted"). |
| Solve is slow on a large design | Solve is a full geometric solve plus a solid-closure check across every tier -- this can take a second or two once a design has over a hundred tiers. This is expected, not a hang. | Wait for it to finish. When solves of a design take longer than the Auto-Solve time you chose, the program stops solving it after every edit; press **Solve** when you are ready (Chapter 5). |
| Deep Solve takes minutes | Deep Solve is a separate, much slower external verification pass -- a mean of roughly 68 solves per design on the app's own reference corpus. This is normal for Deep Solve specifically, not for ordinary Solve. | Let it finish, or click **Cancel**: the search checks the cancel request inside each pipeline run, stops within milliseconds and keeps no result (Chapter 8). |
| Deep Solve button is grayed out, saying it needs the design's printed proportions | This design has no printed proportions (Vol/W^3, L/W, C/W, P/W, H/W) recorded in the library to verify against, as with a brand-new design. | Nothing to fix. Deep Solve has nothing to check the design against (Chapter 8). |
| Deep Solve button is grayed out, saying every tier is pinned | Every tier is still pinned exactly as imported -- there is nothing Deep Solve could move even if it found a discrepancy. | Adopt at least one tier first (Chapter 8), then try again. |
| Deep Solve on a concave design says *flat stone* | Deep Solve verifies the flat stone against the printed proportions; concave tools are not part of printed proportions. The hint and the verdict line both say so. | Nothing to fix. A pass means the flat facets reproduce the printed figures, not that the carved stone was checked. Do not enter figures measured on the carved stone as printed proportions (Chapter 8). |
| The Optimize button is off and says `Every available angle is pinned. Turn on "Vary Anchored Tiers", or adopt a meet.` | An imported design starts with every tier pinned to the depth of the file. This is expected, not broken. | Tick **Vary Anchored Tiers** on the Optimize tab, or adopt the meet of at least one tier (both in the Advanced interface; Chapter 8). |
| Optimize will not move a particular tier | That tier is the table, the culet or the girdle, which Optimize never turns; or it is pinned to a depth while **Vary Anchored Tiers** is off (Advanced interface); or its strategy is uncertain, as in the row above about "Least-squares est." | Adopt the tier if it is pinned and you want it free; otherwise fix the uncertain solve first, see Chapter 8, "When a Tier's Strategy Cannot Be Trusted". |
| The Solve button reads "Solving..." and does not react to a click | Every solve runs in the background, and so does the automatic one after an edit. A small design is solved in a moment. | Wait for it, or press **Cancel** inside the button (or **Cancel Solve** in the menu behind its chevron). The solver stops within a moment and its result is discarded, because a solve has no partial result to keep. Solve again when you are ready (Chapter 5). |
| A dialog titled "This Design Is Not a Closed Solid" appears when saving or exporting | The design does not currently solve to a closed solid, and you are about to write a file anyway. | Click **Cancel** and fix the design first, or **Save Anyway** (**Export Anyway**) to write it with a `NOT A CLOSED SOLID` header stamp so the file itself carries the warning (Chapter 11). |
| Save writes a draft even though every block has an anchor tier | The status strip says "This design has ‹N› facet planes; the solver supports up to 400 -- reduce symmetry or split the design." The depths of such a design would be placeholders, so the program saves a draft, as it does for a design that does not solve yet (Chapter 11). | Bring the design down to 400 planes or fewer (fewer indices per tier, or two designs) and save again once it solves. |
| The cutting sheet row reads only `Cut to depth 2.81 mm.` | When that tier is cut, its facets reach no corner of the stone cut so far, so the sheet names no meet point. The sheet names only corners that already exist at that step (Chapter 36). | Nothing is wrong with the design's shape. Cut the tier to the printed depth by measurement, or press **Snap to Meets** in the verdict's list (Chapter 5) to move such depths onto the nearest corner, then check the stone (the snap can cut small tiers away) and the optics. |
| The verdict says "About 22 % of the face is a window: you look straight through it (windowing)." | A part of the face is see-through (the figure here is only an example): most of its light leaves through the pavilion. The Check reads the stone table up. | A pavilion that is fine table up can still leak when the stone is tilted a little. Check the pavilion angles against the material's critical angle (Chapter 6); the Stone tab's RI chip and the RI chart show how low an index the design works in. |
| Fire is a small figure, such as 4 % | Fire is the light that comes back able to show a spectral color under a small lamp, in percent of the light on the face, so it lies between 0 and Brilliance (Chapter 32). | Nothing to fix. It is a share of the light, not a score out of 100: compare it between stones, materials and angles. |
| The cutting sheet row reads `Cut to level girdle.` or `Meet P1 at centerpoint` | These are the short wordings of the sheet: the first for a crown or pavilion tier whose facets all end on the girdle line the earlier tiers set, the second for a tier whose facets meet at the axis of the stone (Chapter 36, "Meet Points on the Sheet"). | Nothing to fix. A tier that cuts into the girdle keeps its "Meet ..." list, and the verdict says "The girdle is not level". |
| The verdict says "The girdle is not level" | Facets cut into the girdle line and thin the girdle in places, so it is thinner there than elsewhere (Chapter 5). | Move the named tiers' depth or angle until they stop at the girdle line, or keep the design if the setting will hide it. |
| The window opens with "Opening the design library at ‹path›..." and shows no designs | Another program uses the library file, or its drive does not answer at once. | Wait: your designs appear as soon as the library answers. To work at once, choose **Use Temporary Library**; it keeps work for this session only, so export a copy before closing. When your own library answers later, the banner says so, and a restart opens it. If it cannot be opened, the banner says why, and **Retry Original Library** tries it again. |

## Rendering and Remote Rendering Problems

Ray-Traced is a deterministic approximation. Tint may shift with path length, frost
uses outside-light quadrature, and paths beyond the bounce limit are discarded.
Polarization, double refraction, haze and edge rounding are
not shown; color zones are.
Increasing Smoothing traces more rays at fixed places in every pixel to smooth boundaries. Those optical effects remain unavailable.
Ray-Traced needs no denoising. Metrics and tilt curves keep their existing model.

Remote Ray-Traced work requires peers on the same release. Update the viewer,
coordinator and joined workers together if the handshake refuses a peer (*protocol version
mismatch*).
The GPU path uses Vulkan, DX12 or Metal; OpenGL is not used on the desktop (a machine with
only OpenGL renders on the CPU; setting the environment variable `WGPU_BACKEND=gl` tries it
anyway, at your own risk, since the OpenGL driver layer can crash on exit).
An unavailable or declined local GPU falls back to the CPU; Remote Only retains its
usual refusal behavior when no remote lane can finish the work.

**The shader cache.** Path-Traced and Ray-Traced render on the graphics card, which must
compile its shaders before the first picture. The program does this in the background as soon
as it starts: Ray-Traced first, then Path-Traced, beginning with the open stone's material and
then every other kind of material. A card at the bottom right, **Building the Shader Cache**,
shows a bar for each renderer, and the status strip shows the same activity. **Hide** puts the
card away; the build goes on. A render that waits for its shaders says so in its progress line,
for example "Building the Shader Cache: Path-Traced 3 of 9". The build runs after an install or an
update; later starts load the finished cache and show no card. The card appears only while
shaders are being built, never while they load from the cache; if a start finds part of the
cache missing (a new graphics driver, say), the card comes up from the first missing shader.
The status strip is separate and still shows the activity while a start takes a while. If some shaders could not be built, the card ends with **Shader Cache Partly Built**; the missing ones compile when a renderer first needs them. Some graphics drivers keep no
cache between starts, and the card says so: there only the open stone's shaders are built, at
every start, and another material's shaders when that material is first rendered. With
**Engines** on the **Render** tab set to **CPU** (Advanced interface) nothing is built: the graphics card is not used at all.

**Linux with an AMD graphics card (Mesa's RADV driver).** On Mesa's open AMD Vulkan driver
some stones render wrong on the graphics card: stones with color zones, a play-of-color
structure or oriented inclusions come out too bright or with errors, while the same stone on
the CPU is right. The cause is the driver's shader compiler, not the stone. The first time the
program finds this driver it asks **RADV Shader Workaround**: **Restart With Workaround**
turns off one optimization of the AMD shader compiler and restarts the program (you are asked
about unsaved changes first), **Not Now** asks again at the next start, and **Don't Use It**
never asks again. With the workaround on, GPU rendering is about 10 % slower, and the start
after switching it on builds the shader cache again, once.
Change the answer later in **Edit > Preferences > Graphics Driver > RADV Shader Workaround**
(the section exists on Linux only); the switch takes effect after a restart, and **Restart
Now** restarts at once. It only concerns Mesa's AMD driver: NVIDIA, Intel and Windows or macOS
drivers are never asked and never changed. A value of `ACO_DEBUG` that you set yourself in the
environment is left alone. A headless worker has the same switch as a command-line option
(`--radv-workaround on|off`, see the worker's `--help`).

| Symptom | Cause | Fix |
|---|---|---|
| "The coordinator failed (the coordinator was silent for ‹time›)" | The app sent work to the coordinator and got no response at all -- not even a routine status update -- for longer than the allowed wait: 8 seconds once a job is underway, or a more generous 30 seconds for a brand-new job's very first response. A picture that is still arriving is not counted as silence, as long as it comes faster than 256 KiB per second. | With **Local + Remote** selected, the app finishes the job locally automatically and tells you it happened -- no action needed beyond checking the worker later. With **Remote Only** selected, switch to **Local + Remote** or **Local Only** and retry (Chapters 9-10). |
| "‹name› cannot be reached. This computer renders the live picture. Test Connection in File > Remote Rendering... says why." | The coordinator is switched off, asleep or in another network, or its certificates have expired. | Press **Test Connection** in **File > Remote Rendering...** (Chapter 10). The live view asks the coordinator again when you move the picture. |
| Worker keeps going silent | The worker machine may be asleep, unreachable, or its render-serving program may have stopped. | Check that the worker machine is on and awake, still reachable on your network (same network, VPN still connected, no firewall change), and that its serving process is still running (Chapter 10). |
| Test Connection fails with a message starting "TLS error: ..." | A problem with the mutual-TLS handshake itself -- often an expired or mismatched certificate bundle. | Re-generate or re-request the certificate bundle (Chapter 10) and re-enter it; confirm the worker's own certificates have not been reissued or revoked since you last connected. |
| Test Connection fails with "not a valid coordinator address: ..." | The **Address (host:port)** field is not a usable hostname or IP. | Re-check the address you entered against what the worker's operator gave you. |
| Test Connection fails with a message starting "connection error: ..." | An ordinary network problem -- the worker is unreachable at that address, or a firewall is blocking it. | Confirm the address and port, that the worker machine is on and reachable, and that no firewall is blocking the connection. |
| Test Connection succeeds but says "library only (no render capacity)" | The remote has nothing to render with: it was built without render support, or it is a coordinator started without `--render` that no worker has joined yet. | This is not a fault; use it for browsing/mirroring its library (Chapter 10). For remote rendering, ask its operator to join a worker to it or start it with `--render`. |
| An HDR-lit scene renders locally with the note "The coordinator does not support HDR maps. This picture renders on this computer." | The coordinator does not report HDR support -- typically its asset cache could not be opened. | Ask the coordinator's operator to check the asset cache (the worker README, on HDR maps). Studio-lit scenes are unaffected (Chapter 10). |
| "This HDR map cannot be sent to the coordinator. This picture renders on this computer." | The loaded map has no source file the app could send. | Load the map from a `.hdr` file, or render that scene locally (Chapter 10). |
| *Security warning:* "‹address› did not present the certificate authority this token was issued for. This is not an ordinary connection problem -- it means either the address is wrong, or something between you and the coordinator is impersonating it." during enrollment | The address you redeemed the token against is not the worker your token was actually issued for -- possibly a wrong address, or something intercepting the connection. | Stop. Do not retry against a different address on your own judgment -- confirm the correct address with whoever gave you the token first (Chapter 10). |
| "This token was not accepted -- it may be mistyped, already used, or expired (tokens are single-use and expire 180 seconds after being issued). Ask for a fresh one and try again." | Enrollment tokens are single-use and expire 180 seconds after being issued. | Ask whoever manages the worker for a fresh token and redeem it promptly (Chapter 10). |
| The live picture or an export uses the CPU although the computer has a graphics card | The card could not take the current scene: it is missing or stopped responding, or the scene uses an HDR map too large for its buffers. (Concave tools, Chapter 16, are traced on the graphics card like any other facet.) | Nothing is wrong, and nothing fails to render. If it is always so, look at **Engines** on the **Render** tab (Advanced interface): the choice **CPU** switches the graphics card off (Chapter 33). |
| High-resolution export fails outright partway through | You have **Remote Only** selected and the coordinator failed 5 times in a row, or it refused the picture. | Switch to **Local + Remote** and re-export, or fix the coordinator first (Chapter 9). |
| "Cannot export (‹reason›)." after **Export Edited .asc...** | The design is not currently in a solvable state. | Solve the design successfully first (Chapter 5), then export. |
| A render job is **Failed** with "The HDR map ... changed since the job was added." | The `.hdr` file the job's lighting uses was edited, replaced or moved after you added the job. | Put the original file back and press **Resume**, or add the job again from the export dialog (Chapter 23). |
| A render job is **Failed** with "The folder ‹folder› belongs to another render job or already holds frames from another export." | The frame folder of a tilt video already holds frames, or a marker, from a different job or export. | Choose another folder when you add the job, or delete the frames in that folder, then press **Restart** (Chapter 23). |
| The exported script does nothing on Windows, or PowerShell says running scripts is disabled | Windows blocks unsigned scripts by default. | Run it as `powershell -ExecutionPolicy Bypass -File run-render-jobs.ps1` (Chapter 23). |

## Library Problems

| Symptom | Cause | Fix |
|---|---|---|
| A design's notes contain leftover web-page text, or only one tier (crown or pavilion) is stored where you would expect two | The design came from a design-sharing source whose import left web-page text in the notes or dropped a tier. | Import the design again from its original file. If the library is a remote one, ask the person who runs it. |
| The library seems to have lost designs you had before | You most likely started the program from a different folder than usual: the library file is looked for in the folder the program is started from (Chapter 1). | Start the program the same way you did before. Your designs are not deleted, just not the ones this session is looking at. |

## Log File

An app started with `--log` (for example `pleochroma-cut --log`) writes a
plain-text log file, `pleochroma-cut.log`, next to the
app's executable — falling back to the system temp folder if that
location is not writable (Program Files, a read-only mount). By default
it logs at `warn` for everything, with this app's own two crates turned
up to `info`: the geometry/solver library (`pleochroma`) and the app
itself (`pleochroma_cut`). The same messages also print to stderr when a
console is attached — a debug build, or the app started from a terminal;
a normal release-build launch has no console, so without `--log` those
messages go nowhere.

To see more detail while reproducing a problem, set the `RUST_LOG`
environment variable before starting the app — for example
`RUST_LOG=pleochroma=debug,pleochroma_cut=debug` for both of this app's
own crates at debug level, or `RUST_LOG=trace` for the noisiest level
everywhere. `RUST_LOG`, when set, replaces the default filter above
entirely rather than adding to it.

If you are filing a bug report, restart with `--log`, reproduce the problem and
attach `pleochroma-cut.log` (from beside
the executable, or the temp folder if that is where it landed) — it is
the single most useful thing to include alongside a description of what
you were doing. An internal error additionally writes an entry to
`pleochroma-cut-panic.log` in the same location: the time (UTC), the
program's version, the message, the thread it happened on and a full
backtrace. Attach that file too if it exists, and say when your problem
happened, so the right entry can be told from older ones.

If the program cannot start, a message names the reason, and the same text is added to `pleochroma-cut-panic.log`.

## Known Limitations

- **Exit collection changes what a render costs.** The app renders with exit collection
  (Chapter 9). A render with a fixed number of samples takes somewhat longer per sample, but
  it is much cleaner. Frames with an HDR map, Daylight + Sun,
  a stone with tools, a rough or ground surface, or Tray Reflection fall back to the classic
  estimator and are noisier.
- **The live margin estimate under an angle field ignores custom materials.**
  Export Edited .asc, Save, the cutting sheet, the Solid view's windowing-risk
  hatch and a tier row's margin mark all resolve a custom material's own RI
  (Chapter 6), but the small estimate shown while you type an angle uses the
  built-in materials only. For a design whose Material names a custom
  material with no RI override, it can differ a little from the row's margin mark until
  you commit the angle. Set an explicit RI override matching the custom
  material's own value if you notice this (Chapter 6).
- **Deep Solve never modifies the design.** It is a read-only diagnostic
  that reports and suggests; nothing it finds is written back to the tier
  table unless you separately make the same change yourself (Chapter 8).
- **The stone effects of a library design are not remembered.** The Stone tab's effects
  (Inclusion Haze, Crystal Axis, Frosted Girdle, Edge Rounding) are saved
  with a design open in the editor. A library design shown view-only (while the
  open design has unsaved changes, or while an Optimize, Deep Solve or Angle Sweep
  runs) shows them without saving: they start from the defaults for every design and
  are lost when you open another (Chapter 2).
- **Material effects and the girdle width belong to the design.** Each design keeps
  its own; a file that states none opens with the effects off (Chapter 11).
- **Titanite (Sphene) and Rutile are extreme cases.** Both carry birefringence and
  dispersion far beyond the other built-in render materials. They are in the Stone
  tab's material lists like every other built-in (Appendix C).
- **The two render paths agree on the daylight spectrum and on Quartz.** The
  "D65 Daylight" lighting presets use the tabulated measured daylight
  spectrum on the graphics card as well as on the CPU, and every built-in
  material with a wavelength-dependent birefringence curve (the list is in
  Appendix C)
  traces that curve on both paths. A picture
  routed to the graphics card therefore differs from the CPU one only by
  sampling noise (Appendix C).
- **The app talks to exactly one coordinator.** Spreading work over several
  machines is the coordinator's job: let them join it and point the app at
  the coordinator (Chapter 10).
- **"Final Picture" transfer does not combine with your own samples in the live
  view.** There the coordinator renders the whole settled image and your own CPU/GPU sit
  it out. A still export or tilt video can still have your computer trace a share
  (Local + Remote with **Final-Picture Exports: This Machine Renders a Share Too**
  on in the Advanced interface, Chapter 10). If the
  coordinator ever answers that it cannot send finished pictures, the app falls
  back to full data once, with a note (Chapter 10).
- **Render jobs run one at a time, and only start when you press Start Queue.**
  Only one export runs at a time: while a picture or video you started from
  its own dialog renders, **Start Queue** is grayed out, and while a queue job
  renders, the dialogs' export buttons are grayed out. **Add to Queue** stays
  available (Chapter 23).
- **A render job uses the coordinator of the moment.** It takes the one set up in **File > Remote Rendering...** when it runs, not
  the one that was set up when you added it (Chapter 23).
- **A paused still picture starts again from the beginning.** A paused tilt
  video keeps its frames, which can take many gigabytes at large sizes, until
  it finishes or you delete the folder (Chapter 23).
- **Hybrid and remote renders of the same job are only statistically the same.**
  A fixed CPU-only or GPU-only split gives the same picture every time
  (Chapter 23).
- **The Rough Planner hands the editor a convex piece, without the inclusions.**
  **Open in Editor** gives the design the planned stone's sawn piece as its
  preform. That piece is convex: for a scanned rough it follows the rough's
  outline, not its true surface, so a notch in the scan is not in the piece.
  Inclusions you modeled in the planner are not drawn or checked in the editor.
  To give the design a plain rough again, press **Apply Preform**, which replaces
  the piece with a block or cylinder (Chapter 15).

## Next Steps

Appendix A collects the faceting and optics terms used throughout this
manual; Appendix B lists every keyboard shortcut this app actually has;
Appendix C tables every built-in render material's optical properties.
