# 12. Troubleshooting and Limitations

## What You Will Do

This chapter is a quick-reference table of symptom, cause, and fix for the
problems you are most likely to run into, followed by a single consolidated
list of the app's current limitations gathered from earlier chapters into
one place.

## Solving Problems

| Symptom | Cause | Fix |
|---|---|---|
| Status strip reads `Not solved -- click Solve to compute masts and validate this design.` | The design is **stale**: some edit (a tier edit, Remove, Apply Preform, Undo/Redo, or loading in the first place) happened since the last Solve. This is normal, not an error. | Click **Solve** (Chapter 5). |
| `Crown has no anchor: set one of its tiers to Center Point, or give one a depth or a girdle thickness.` or the same for `Pavilion` | The crown or the pavilion has no anchor tier. Meet-point geometry alone can never fix a block's overall size. | Set one of that block's tiers to **Center Point** in Meets (it needs no number, Chapter 4), or give one tier a depth or a girdle thickness: an **Exact Scale Value**, a **Cut to Depth**, a **Girdle** or a **Table** value (Chapter 4). The tier table's own **Add Anchor** button on one of that block's rows opens the form on Exact Scale Value (Chapter 3). Then Solve again. |
| `Girdle has no anchor: add a tier with an exact scale value.` | The girdle has no tier of kind **Exact Scale Value**. | Add an **Exact Scale Value** tier to the girdle (Chapter 4), or click the tier table's own **Add Anchor** button on one of its rows (Chapter 3), then Solve again. |
| `crown and pavilion are both cut to a center point -- give one tier a girdle thickness, so the two halves have a distance` | Both the crown and the pavilion are placed by Center Point, and no tier states a girdle thickness. | Give one tier a girdle thickness in Meets (Girdle, in millimeters or in percent of the stone's width), then Solve again. |
| `a millimeter target needs a girdle width -- set Girdle Width (mm) on the Preform tab` | A tier holds a target in millimeters (Cut to Depth, or a Girdle or Table value in mm) and the design has no stone size. | Set **Girdle Width (mm)** on the Preform tab's Yield group, or switch a Girdle or Table value to **%** (percent of the stone's width), which needs no stone size (Chapter 4). A Cut to Depth value stays in millimeters. |
| `Degenerate: only N distinct vertex(es), volume <value or "non-finite"> -- check tier 5 (Girdle), tier 8.` | The facets bound a region, but it is not a valid solid -- usually two facets meeting somewhere they should not, or a wrong angle/constraint on a recently edited tier. The trailing "check ..." clause, when present, already names the likeliest tier(s). | Check the named tier(s) first, or otherwise whichever you edited most recently, especially ones sharing an anchor or a named-facet reference (Chapter 5). |
| `Unbounded: tier 3 (P1) never close the solid.` | One or more facet planes never meet enough neighbours to close the stone in some direction; the message names the tier(s) by number and name. | Check the named tier(s) for a missing meet partner, or an angle too shallow/steep to intersect its neighbours (Chapter 5). |
| MAST/SOLVE columns show `-`, `?`, or amber **not solved** / **no anchor yet** | Same staleness or missing-anchor causes as above, scoped to one tier. | Solve the whole design; if a single tier still will not resolve, check that its block has an anchor and that its Meets constraint names real, existing facets. |
| SOLVE column shows bold amber **Least-squares est.** or **FAILED (untrusted)** | The solver could not derive that tier's mast from real geometry and fell back to an estimate or a placeholder. | Treat the design as not actually finished. Review the tier's constraint and its neighbours; re-solve after changes. |
| Solve is slow on a large design | Solve is a full geometric solve plus a solid-closure check across every tier -- this can take a second or two once a design has over a hundred tiers. This is expected, not a hang. | Wait for it to finish; this is exactly why Solve is a deliberate button press rather than something that reruns on every keystroke (Chapter 5). |
| Deep Solve takes minutes | Deep Solve is a separate, much slower external verification pass -- a mean of roughly 68 solves per design on the app's own reference corpus. This is normal for Deep Solve specifically, not for ordinary Solve. | Let it finish, or click **Cancel** to stop waiting (the background computation keeps running to completion regardless; its result is simply discarded) -- Chapter 8. |
| Deep Solve button is grayed out, saying it needs the design's printed proportions | This design has no printed proportions (Vol/W^3, L/W, C/W, P/W, H/W) recorded in the catalog to verify against, as with a brand-new design. | Nothing to fix. Deep Solve has nothing to check the design against (Chapter 8). |
| Deep Solve button is grayed out, saying every tier is pinned | Every tier is still pinned exactly as imported -- there is nothing Deep Solve could move even if it found a discrepancy. | Adopt at least one tier first (Chapter 8), then try again. |
| Deep Solve on a concave design says "flat stone" | Deep Solve verifies the flat stone against the printed proportions; concave tools are not part of printed proportions. The hint and the verdict line both say so. | Nothing to fix. A pass means the flat facets reproduce the printed figures, not that the carved stone was checked. Do not enter figures measured on the carved stone as printed proportions (Chapter 8). |
| Optimize button is grayed out: "Every tier is currently pinned as a scale reference..." | A freshly loaded catalog design starts with zero free tiers -- this is expected, not broken. | Adopt at least one tier's real meet constraint, or author one by hand (Chapter 8). |
| Optimize will not move a particular tier | That tier is either pinned as an Exact Scale Value (including the girdle, which Optimize never moves), or its SOLVE strategy is still uncertain (Least-squares est. / FAILED / not solved / blocked / no anchor yet). | Adopt the tier if it is pinned and you want it free; otherwise fix the uncertain solve first -- see "Trusting the SOLVE Column" (Chapter 8). |
| Clicking Solve turns the button into **Abandon Solve** instead of Cancel | A background solve (a design of more than 16 tiers, or an auto-solve) has no partial result to keep, so the same button is relabeled Abandon rather than Cancel. It stops the solver within a sweep or pipeline run, typically a few milliseconds, and discards the result (Chapter 5). | Nothing to fix; click it to stop waiting, then Solve again when you are ready. |
| A dialog titled "This Design Is Not a Closed Solid" appears when saving or exporting | The design does not currently solve to a closed solid, and you are about to write a file anyway. | Click **Cancel** and fix the design first, or **Save Anyway** (**Export Anyway**) to write it with a `NOT A CLOSED SOLID` header stamp so the file itself carries the warning (Chapter 11). |
| Save writes a **draft** even though every block has an anchor tier | The design has more facet planes than the solver can verify (currently more than 400 total planes) -- the masts it would otherwise produce are untrustworthy placeholders, so the app saves a draft instead, the same as a design with no anchor tiers yet (Chapter 11). | Reduce the design's total plane count (fewer indices per tier, or split the design) and save again once it solves within the limit. |
| The cutting sheet row reads only `Cut to depth 2.81 mm.` | When that tier is cut, its facets reach no corner of the stone cut so far, so the sheet names no meet point. The sheet names only corners that already exist at that step (Chapter 11). | Nothing is wrong with the design's shape. Cut the tier to the printed depth by measurement, or press **Snap to Meets** in the verdict's list (Chapter 5) to move such depths onto the nearest corner, then check the stone (the snap can cut small tiers away) and the optics. |
| The verdict says "About 22 % of the stone leaks light straight out of the bottom when the stone is tilted by 10° (windowing). Table up it is about 9 %." | The windowing Check takes the larger of the table-up figure and the figure with the stone tilted by 10° on its four profile axes (the figures here are only an example). Here the tilted reading is the larger one, so the sentence names the tilt and gives the table-up figure too. The tilted figure comes from a calculation that runs a moment after a solve, so the sentence can appear or change a moment after the solve lands. | A pavilion that is fine table up can still leak when the stone is tilted a little. Check the pavilion angles against the material's critical angle (Chapter 6); the Stone tab's RI chip and the RI chart show how low an index the design works in. |
| The cutting sheet row reads `Cut to level girdle.` or `Meet P1 at centerpoint` | These are the short wordings of the sheet: the first for a crown or pavilion tier whose facets all end on the girdle line the earlier tiers set, the second for a tier whose facets meet at the axis of the stone (Chapter 11, "Meet Points on the Sheet"). | Nothing to fix. A tier that cuts into the girdle keeps its "Meet ..." list, and the verdict says "The girdle is not level". |
| The verdict says "The girdle is not level" | Facets cut into the girdle line and thin the girdle in places, so it is thinner there than elsewhere (Chapter 5). | Move the named tiers' depth or angle until they stop at the girdle line, or keep the design if the setting will hide it. |

## Rendering and Remote-Worker Problems

Ray-Traced is a deterministic approximation. Tint may shift with path length, frost
uses outside-light quadrature, and paths beyond the bounce limit are discarded.
Polarization, double refraction, haze, zoning and edge rounding are
not shown.
Increasing AA taps smooths boundaries; it does not restore those optical models.
Ray-Traced needs no denoising. Metrics and tilt curves keep their existing model.

Remote Ray-Traced work requires matching protocol-44 peers. Update the viewer,
coordinator and joined workers together if the handshake refuses an old version.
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
for example "Building shader cache: Path-Traced 3 of 9". The build runs after an install or an
update; later starts load the finished cache and show no card. The card appears only while
shaders are being built, never while they load from the cache; if a start finds part of the
cache missing (a new graphics driver, say), the card comes up from the first missing shader.
The status strip is separate and still shows the activity while a start takes a while. Some graphics drivers keep no
cache between starts, and the card says so: there only the open stone's shaders are built, at
every start, and another material's shaders when that material is first rendered. With
**Local Compute** set to CPU nothing is built: the graphics card is not used at all.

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
| "Remote render failed: worker silent for &lt;N&gt;s" | The app sent work to the remote worker and got no response at all -- not even a routine status update -- for longer than the allowed wait: 8 seconds once a job is underway, or a more generous 30 seconds for a brand-new job's very first response (plus the time a large finished picture needs to cross a slow link, while one is in flight). | With **Local + Remote** selected, the app finishes the job locally automatically and tells you it happened -- no action needed beyond checking the worker later. With **Remote Only** selected, switch to **Local + Remote** or **Local Only** and retry (Chapters 9-10). |
| Worker keeps going silent | The worker machine may be asleep, unreachable, or its render-serving program may have stopped. | Check that the worker machine is on and awake, still reachable on your network (same network, VPN still connected, no firewall change), and that its serving process is still running (Chapter 10). |
| Test Connection fails with a message starting "TLS error: ..." | A problem with the mutual-TLS handshake itself -- often an expired or mismatched certificate bundle. | Re-generate or re-request the certificate bundle (Chapter 10) and re-enter it; confirm the worker's own certificates have not been reissued or revoked since you last connected. |
| Test Connection fails with "not a valid worker hostname: ..." | The **Address (host:port)** field is not a usable hostname or IP. | Re-check the address you entered against what the worker's operator gave you. |
| Test Connection fails with a message starting "connection error: ..." | An ordinary network problem -- the worker is unreachable at that address, or a firewall is blocking it. | Confirm the address and port, that the worker machine is on and reachable, and that no firewall is blocking the connection. |
| Test Connection succeeds but says "library only (no render capacity)" | The remote has nothing to render with: it was built without render support, or it is a coordinator started without `--render` that no worker has joined yet. | This is not a fault; use it for browsing/mirroring its library (Chapter 10). For remote rendering, ask its operator to join a worker to it or start it with `--render`. |
| An HDR-lit scene renders locally with the note "This remote doesn't support HDR environments; rendering locally" | The remote does not report HDR support -- typically its asset cache could not be opened. | Ask the remote's operator to check the asset cache (worker README, "HDR environment maps"). Studio-lit scenes are unaffected (Chapter 10). |
| "This HDR environment can't be sent to the remote; rendering locally" | The loaded map has no source file the app could send, or the file is larger than 256 MiB. | Load the map from a smaller `.hdr` file, or render that scene locally (Chapter 10). |
| "Security warning: &lt;address&gt; did not present the certificate authority this token was issued for..." during enrollment | The address you redeemed the token against is not the worker your token was actually issued for -- possibly a wrong address, or something intercepting the connection. | Stop. Do not retry against a different address on your own judgement -- confirm the correct address with whoever gave you the token first (Chapter 10). |
| "This token was not accepted -- it may be mistyped, already used, or expired..." | Enrollment tokens are single-use and expire 180 seconds after being issued. | Ask whoever manages the worker for a fresh token and redeem it promptly (Chapter 10). |
| Live viewport or export silently uses the CPU even though your build has GPU support | The current scene declined the GPU path for this frame or batch -- either this machine has no usable graphics adapter (or it stopped responding), or the scene uses an HDR environment map too large for the graphics card's buffer limits. (Concave tools, Chapter 16, are traced on the graphics card like any other facet.) | This is a normal, per-frame fallback, not an error -- nothing fails to render. If you expect GPU rendering and never see it, confirm your build was compiled with GPU support and that **Local Compute** is not set to plain **CPU** (Chapter 2). |
| High-resolution export fails outright partway through | You have **Compute: Remote Only** selected and a remote chunk timed out or failed, with no local fallback available to pick up the remainder. | Switch to **Local + Remote** and re-export, or fix the remote worker first (Chapter 9). |
| "Cannot export: &lt;reason&gt;" when clicking Export Edited .asc from the editor | The design is not currently in a solvable state. | Solve the design successfully first (Chapter 5), then export. |
| A render job is **Failed** with "The HDR map ... changed since the job was added." | The `.hdr` file the job's lighting uses was edited, replaced or moved after you added the job. | Put the original file back and press **Resume**, or add the job again from the export dialog (Chapter 23). |
| A render job is **Failed** with "The folder ... belongs to another render job." | The frame folder of a tilt video already holds frames, or a marker, from a different job or export. | Choose another folder when you add the job, or delete the frames in that folder, then press **Restart** (Chapter 23). |
| The exported script does nothing on Windows, or PowerShell says running scripts is disabled | Windows blocks unsigned scripts by default. | Run it as `powershell -ExecutionPolicy Bypass -File run-render-jobs.ps1` (Chapter 23). |

## Catalog Problems

| Symptom | Cause | Fix |
|---|---|---|
| A design's notes contain what looks like leftover web-page text, or only one tier (crown or pavilion) is stored where you would expect two | The design was imported from an external design-sharing source whose import left web-page text in the notes or dropped a tier. | Re-sync your catalog against its original source to pick up a clean import. If you do not manage the catalog yourself, ask whoever does to re-run the sync. |
| Catalog seems to have lost designs you had before | You most likely started the program from a different folder than usual -- the catalog file is opened relative to the program's working directory, not a fixed location (Chapter 1). | Start the program the same way you did before. Your designs are not deleted, just not the ones this session is looking at. |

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
you were doing. A crash additionally writes `pleochroma-cut-panic.log` in
the same location, with the panic message, the thread it happened on, and
a full backtrace; attach that too if it exists.

## Known Limitations

- **Exit collection changes what a render costs.** The app renders with exit collection
  (Chapter 9). A render with a fixed number of samples takes somewhat longer per sample, but
  it is much cleaner. The path cache is off with it. Frames with an HDR map, Daylight + Sun,
  a stone with tools, a rough or ground surface, or Tray Reflection fall back to the classic
  estimator and are as noisy as before.- **The live margin estimate under an angle field ignores custom materials.**
  Export Edited .asc, Save, the cutting sheet, the Solid view's windowing-risk
  hatch and a tier row's margin mark all resolve a custom catalog material's own RI
  (Chapter 6), but the small estimate shown while you type an angle uses the
  built-in materials only. For a design whose Material names a custom catalog
  material with no RI override, it can differ a little from the row's margin mark until
  you commit the angle. Set an explicit RI override matching the custom
  material's own value if you notice this (Chapter 6).
- **Deep Solve never modifies the design.** It is a read-only diagnostic
  that reports and suggests; nothing it finds is written back to the tier
  list unless you separately make the same change yourself (Chapter 8).
- **A catalog row's stone effects are not remembered.** The Stone tab's effects
  (Inclusion Haze, Crystal Axis, Frosted Girdle, Edge Rounding) are saved
  with a design open in the editor. A library design shown view-only (while the
  open design has unsaved changes, or while an Optimize, Deep Solve or Angle Sweep
  runs) shows them without saving: they start from the defaults for every row and
  are lost when you open another (Chapter 2).
- **Material effects and the girdle width come from the design only.** The old
  app-wide values for them are applied once, to the first design you open after
  updating, and are ignored afterwards; a design file saved by an older version has no
  effects and opens with all of them off (Chapter 11).
- **The picture shows a generic placeholder for a brand-new, empty
  design.** It reads "Solve to preview" / "Select a design to preview"
  rather than a message that names New Design.../Open as the next
  step -- only the start cards over the picture and the tier table itself
  carry that friendlier empty-state text (Chapter 3).
- **Titanite (Sphene) and Rutile are extreme cases.** Both carry birefringence and
  dispersion far beyond the other built-in render materials. They are in the Stone
  tab's material lists like every other built-in (Appendix C).
- **The two render paths agree on the daylight spectrum and on Quartz.** The
  "D65 Daylight" lighting presets use the tabulated measured daylight
  spectrum on the graphics card as well as on the CPU, and the one built-in
  material with a genuinely wavelength-dependent birefringence curve
  (Quartz, and by extension Amethyst and Citrine, which share its optics)
  traces that curve for the extraordinary ray on both paths. A picture
  routed to the graphics card therefore differs from the CPU one only by
  sampling noise (Appendix C).
- **The app talks to exactly one remote.** Spreading work over several
  machines is the coordinator's job: let them join it and point the app at
  the coordinator (Chapter 10).
- **"Final Picture" transfer does not combine with your own samples.** The
  remote renders the whole image; your own CPU/GPU sit that image out. If a
  remote ever answers that it cannot send finished pictures, the app falls
  back to full data once, with a note (Chapter 10).
- **Loading a remote design into the editor needs a real attached `.asc`
  file on the worker's side.** Clicking a remote design (or "Load Selected") fetches its
  original cutting-instructions file over the network and loads it exactly
  like a local one (Chapter 10). A design with no `.asc` ever attached on
  the worker has nothing genuine to fetch, so this fails with a clear
  error message; a *local* design in the same situation instead loads a
  reconstructed placeholder schedule (every mast at `0.0`, with its own
  warning) since the angle table alone is available for that reconstruction
  without a network round trip.
- **Render jobs run one at a time, and only start when you press Start Queue.**
  A picture or video you start directly from a dialog can render beside a
  queued job, and both are then slower (Chapter 23).
- **A render job uses the remote worker set up in the Remote Coordinator dialog when it runs,** not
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
  Inclusions you modelled in the planner are not drawn or checked in the editor.
  A design file saved with a planned piece needs this build or a newer one, and an
  older build refuses it as an unsupported version. To hand
  such a design to someone with an older build, press **Apply Preform** first, which
  replaces the piece with a Block or Cylinder (Chapter 15).

## Next Steps

Appendix A collects the faceting and optics terms used throughout this
manual; Appendix B lists every keyboard shortcut this app actually has;
Appendix C tables every built-in render material's optical properties.
