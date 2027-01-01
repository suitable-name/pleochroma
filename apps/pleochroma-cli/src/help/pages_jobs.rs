//! The help pages of `render`, `tilt-video`, `image-compare` and `sapphire`. The `@...@` marker
//! lines in the first two are replaced by `super::text`.

pub(super) const RENDER: &str = "\
Usage: pleochroma-cli render JOB.job.json [--out FILE.png] [--local cpu|gpu|cpu+gpu]
                             [--remote HOST:PORT --cert-dir FOLDER]
                             [--compute local|remote|both] [--transfer full|final]
                             [--contribute-local] [--quiet] [--material NAME]
                             [--color-pattern NAME] [--color-variant KEY]
                             [--highlights whiten|keep-color] [--meter]
                             [--stone-shadow on|off] [--tray-reflection PERCENT]
                             [--stone-pose TILT,TURN[,SPIN]]
                             [--raw-out FILE.plraw] [--progress-raw FOLDER] [--sample-offset N]
@ADAPTIVE_USAGE_RENDER@
                             [--path-cache] [--persist-cache] [--cache-dir FOLDER]
                             [--optics-tables] [--verbose]

Renders the still picture a render job file describes. The file is written by the desktop
app's render queue (File > Render Jobs...), which also exports scripts that call this command.
It renders with the app's own engine, so the picture is the one the app would have made.

  --out FILE.png          Write the picture here instead of where the job says.
  --material NAME         Render the job's stone in another built-in material (any letter
                          case), sized for the job's girdle width as the app sizes it. An
                          unknown name is refused with the list of materials.
  --color-variant KEY     Render the job's material in one of its built-in color variants,
                          at the job's girdle width: the full key (ruby.thai) or the part after
                          the dot (thai). An unknown key is refused with the material's keys.
  --color-pattern NAME    Render the stone in one of its material's typical color patterns
                          (Hexagonal Banding, Watermelon, ...; any letter case, spaces or
                          dashes), built on the material's own color as the Color Pattern
                          window builds it. Only the color changes: the job's Crystal Axis,
                          haze and edge rounding stay. But a Watermelon or Reverse Watermelon
                          also turns the Crystal Axis through the table, as the app does. Not
                          with --color-variant.
  --highlights RULE       How colors too bright for the screen are shown: keep-color (default,
                          they keep their hue and saturation and are dimmed; only light
                          brighter than white turns white) or whiten (they keep their
                          brightness and turn paler). With a coordinator, whiten needs
                          --transfer full.
  --meter                 Read the job's exposure as a correction on top of the lighting's
                          light meter, as the app meters its live view (white paper shows the
                          same under every lighting). For a job written before the meter or by
                          hand; a job lit by an HDR map keeps its exposure.
  --stone-shadow on|off   Override Stone Shadow. Studio lights with a backdrop only.
                          Computes a Final quality map before the first sample. Tilt-video
                          takes it too.
  --tray-reflection PERCENT
                          Override Tray Reflection: how mirror-like the surface under the
                          stone is, as its reflectance straight on, 0 to 100 (0 is the matte
                          tray). About 4 looks like black acrylic or glass, 100 is a mirror;
                          glancing views reflect more. Studio lights with a backdrop only.
                          Written to the job as format 4 (format 5 with color zones, 6 with
                          a turned HDR map). Tilt-video takes it too.
  --stone-pose TILT,TURN[,SPIN]
                          Stand the stone on the tray in this pose: TILT 0 to 180 degrees
                          (90 stands the table upright), TURN and SPIN 0 to 360. Written to
                          the job as format 8. Not for tilt-video.
  --engine path|ray    Replace the job renderer: spectral Path-Traced or deterministic Ray-Traced.
                          Ray uses the job AA tap count; its tint follows the absorption spectrum.
  --local ENGINES         The engines of this computer: cpu, gpu or cpu+gpu (default cpu+gpu).
                          gpu needs a build with the gpu feature; without it everything renders
                          on the processor and a note says so.
                          A gpu build keeps the graphics card's compiled shaders in the pleochroma
                          folder of your user cache folder; this only speeds up the next start.
                          The first GPU render after an install or an update compiles them; the
                          CLI says so.
  --radv-workaround on|off
                          Mesa's RADV driver (AMD, Linux, gpu build) mis-schedules the GPU kernel,
                          so some zoned stones (opal) and stones with oriented inclusions
                          render wrong. on sets
                          ACO_DEBUG=nosched (about 10 % slower GPU). Default: on only with an AMD
                          GPU on the amdgpu kernel driver. PLEOCHROMA_RADV_WORKAROUND does the
                          same; an ACO_DEBUG you set yourself is left alone.
  --remote HOST:PORT      Also render on a coordinator. Needs --cert-dir.
  --cert-dir FOLDER       The folder with ca.pem, client.pem and client.key. Needs --remote.
  --compute WHERE         Replace the job's choice: local, remote or both. remote and both
                          need --remote.
  --transfer WHAT         Replace the job's choice: full (raw sample data) or final (the
                          finished picture only).
  --contribute-local      With --transfer final: this computer renders a share too.
  --quiet                 No progress lines (notes and errors are still printed).
@VERBOSE@
  --raw-out FILE.plraw    Also write the finished picture as a PLRAW1 file, for image-compare:
                          per pixel the mean CIE XYZ before the tone map, and the number of
                          samples behind it. The PNG is written as usual. Not with a
                          coordinator's finished picture (--transfer final).
  --progress-raw FOLDER   Also write PLRAW1 snapshots FOLDER/spp_NNNNNN.plraw (NNNNNN is the
                          samples per pixel) at every power of two from 16 up, and the final
                          image. A snapshot is taken at the first batch boundary at or after
                          the power of two; the file says how many samples it holds. Only for
                          a render on this computer (not with --compute remote or both).
  --sample-offset N       Start at sample N instead of 0 (a whole number). The same samples per
                          pixel, drawn from other sample indices: a second, independent
                          render of the same picture. Not with --engine ray, nor with
                          --transfer final.
@ADAPTIVE_FLAGS_RENDER@
  --path-cache            Shade the stone from a path cache: the paths of light inside it are
                          worked out once per pixel and reused for every sample. It is a quick
                          preview for trying lights on a kept view: facet edges are approximate,
                          so render the final picture without it. Used only together with
                          --persist-cache (a cache that is not kept never repays its build, and
                          a note says so). Uses memory (a note gives the size and where it
                          lives); a stone it cannot serve (the stone shadow, the tray
                          reflection, opal, frosted facets, a scattering body, concave tiers)
                          renders as without it, and a note says why. Overrides the job's own
                          path cache setting. Not with --engine ray. Renders this run with the
                          branching estimator, which the path cache needs; the run says so.
  --persist-cache         Keep the path cache on disk for re-renders of the same view, light
                          changes included; implies --path-cache. A second run loads it instead
                          of building it.
  --cache-dir FOLDER      Where kept path caches live. Default: the app's render_cache folder,
                          beside its settings file. Only used when a cache is kept.
  --optics-tables         Read the Fresnel reflection and transmission and the absorption
                          exponential from lookup tables built for the job's material (accurate
                          to about 2e-5), on the processor and on the graphics card alike,
                          instead of computing them at every interface. The picture is the same
                          within the tables' accuracy but not bit for bit. Whether it renders
                          faster depends on the machine (it is off by default). Only for the
                          Path-Traced renderer; a coordinator renders without the tables. Not
                          with --engine ray.

Output: standard output is the path of the picture written, one line. Standard error carries
the progress and the estimated time left (one rewritten line on a terminal, a line per 10
percent otherwise), notes, and the line 'wrote PATH'. A name that is taken is not
overwritten: the job's name gets ' (2)' and so on.

Exit codes: 0 done; 1 the command line is wrong, or the job file holds a tilt video;
2 the job file cannot be used (not a job file, newer format, invalid values, an HDR map that
is missing or changed); 3 a file could not be read or written; 5 the render failed or was
stopped.
";

pub(super) const TILT_VIDEO: &str = "\
Usage: pleochroma-cli tilt-video JOB.job.json [--out-dir FOLDER] [--restart]
                                  [--local cpu|gpu|cpu+gpu] [--remote HOST:PORT --cert-dir FOLDER]
                                  [--compute local|remote|both] [--transfer full|final]
                                  [--contribute-local] [--quiet] [--material NAME]
                                  [--color-pattern NAME] [--color-variant KEY]
                                  [--highlights whiten|keep-color] [--meter]
                                  [--stone-shadow on|off] [--tray-reflection PERCENT]
                                  [--raw-out FOLDER] [--sample-offset N]
@ADAPTIVE_USAGE_TILT@
                                  [--path-cache] [--persist-cache] [--cache-dir FOLDER]
                                  [--optics-tables] [--verbose]

Renders the tilt performance video a render job file describes: every frame as a picture,
then the video. The file is written by the desktop app's render queue (File > Render Jobs...),
which also exports scripts that call this command. It renders with the app's own engine.

A video resumes by default. Frames the same job already wrote to its folder are kept, and
only the missing ones are rendered, so a run that stopped part way (Ctrl+C, a power cut)
continues where it stopped. Frames are written atomically. --restart deletes this job's
frames first and starts at frame one. A folder that holds another job's frames is refused.
Frames made with the branching estimator (a run with --path-cache or --persist-cache, or an
older job file) are not continued by a run with exit collection, nor the reverse: --restart
renders them again.

  --out-dir FOLDER        The frame folder, instead of the one the job names.
  --restart               Start again from the first frame.
  --material NAME         Render the job's stone in another built-in material (any letter
                          case), sized for the job's girdle width as the app sizes it. An
                          unknown name is refused with the list of materials.
  --color-variant KEY     Render the job's material in one of its built-in color variants,
                          at the job's girdle width: the full key (ruby.thai) or the part after
                          the dot (thai). An unknown key is refused with the material's keys.
  --color-pattern NAME    Render the stone in one of its material's typical color patterns
                          (Hexagonal Banding, Watermelon, ...; any letter case, spaces or
                          dashes), built on the material's own color as the Color Pattern
                          window builds it. Only the color changes: the job's Crystal Axis,
                          haze and edge rounding stay. But a Watermelon or Reverse Watermelon
                          also turns the Crystal Axis through the table, as the app does. Not
                          with --color-variant.
  --highlights RULE       How colors too bright for the screen are shown: keep-color (default,
                          they keep their hue and saturation and are dimmed; only light
                          brighter than white turns white) or whiten (they keep their
                          brightness and turn paler). With a coordinator, whiten needs
                          --transfer full.
  --meter                 Read the job's exposure as a correction on top of the lighting's
                          light meter, as the app meters its live view. A job lit by an HDR map
                          keeps its exposure.
  --stone-shadow on|off   Override the job's Stone Shadow in every frame. Studio lights with a
                          backdrop only. Computes a Final quality map before the first sample.
  --tray-reflection PERCENT
                          Override the job's Tray Reflection: how mirror-like the surface under
                          the stone is, as its reflectance straight on, 0 to 100 (0 is the
                          matte tray). About 4 looks like black acrylic or glass, 100 is a
                          mirror. Studio lights with a backdrop only.
                          Each of these options makes a different video: give it its own
                          --out-dir (the folder of the plain run is refused as another job's).
  --engine path|ray      Replace the job renderer: spectral Path-Traced or deterministic Ray-Traced.
                          Ray uses the job AA tap count; its tint follows the absorption spectrum.
  --local ENGINES         The engines of this computer: cpu, gpu or cpu+gpu (default cpu+gpu).
                          gpu needs a build with the gpu feature; without it everything renders
                          on the processor and a note says so.
                          A gpu build keeps the graphics card's compiled shaders in the pleochroma
                          folder of your user cache folder; this only speeds up the next start.
                          The first GPU render after an install or an update compiles them; the
                          CLI says so.
  --radv-workaround on|off
                          Mesa's RADV driver (AMD, Linux, gpu build) mis-schedules the GPU kernel,
                          so some zoned stones (opal) and stones with oriented inclusions
                          render wrong. on sets
                          ACO_DEBUG=nosched (about 10 % slower GPU). Default: on only with an AMD
                          GPU on the amdgpu kernel driver. PLEOCHROMA_RADV_WORKAROUND does the
                          same; an ACO_DEBUG you set yourself is left alone.
  --remote HOST:PORT      Also render on a coordinator. Needs --cert-dir.
  --cert-dir FOLDER       The folder with ca.pem, client.pem and client.key. Needs --remote.
  --compute WHERE         Replace the job's choice: local, remote or both. remote and both
                          need --remote. remote traces nothing on this computer (it only
                          receives and saves the frames and encodes the video); if the
                          remote is missing or drops, the run stops with an error and a
                          later run continues from the frames already written.
  --transfer WHAT         Replace the job's choice: full (raw sample data) or final (the
                          finished picture only).
  --contribute-local      With --transfer final: this computer renders a share too.
  --quiet                 No progress lines (notes and errors are still printed).
@VERBOSE@
  --raw-out FOLDER        Also write every frame this run renders as a PLRAW1 file,
                          FOLDER/frame_NNNN.plraw, numbered like the PNG frames, for
                          image-compare: per pixel the mean CIE XYZ before the tone map, and
                          the number of samples behind it. A frame that is only copied from an
                          earlier pose, or was already on disk, gets none. Not with a
                          coordinator's finished pictures (--transfer final).
  --sample-offset N       Start every frame at sample N instead of 0 (a whole number): a
                          second, independent render of the same video. Not with --engine ray,
                          nor with --transfer final. (--progress-raw is for render only.)
@ADAPTIVE_FLAGS_TILT@
  --path-cache            Shade the stone of every frame from a path cache: the paths of light
                          inside it are worked out once per pixel and reused for every sample.
                          A quick preview with approximate facet edges, used only together with
                          --persist-cache. Uses memory (a note gives the size and where it
                          lives); a stone it cannot serve renders as without it, and a note says
                          why. Overrides the job's own path cache setting. Not with --engine ray.
                          Renders this run with the branching estimator, which the path cache needs;
                          the run says so.
  --persist-cache         Keep every frame's path cache on disk for re-renders; implies
                          --path-cache. Takes disk space (the Preferences limit applies).
  --cache-dir FOLDER      Where kept path caches live. Default: the app's render_cache folder,
                          beside its settings file. Only used when a cache is kept.
  --optics-tables         Read the Fresnel reflection and transmission and the absorption
                          exponential of every frame from lookup tables built for the job's
                          material (accurate to about 2e-5), on the processor and on the
                          graphics card alike. The frames are the same within the tables'
                          accuracy but not bit for bit, so this makes a different video: give
                          it its own --out-dir. Off by default; whether it renders faster
                          depends on the machine. A coordinator renders without the tables.
                          Not with --engine ray.

Output: standard output is the path written, one line: the MP4 or GIF, or the frame folder
when no video could be made (a note says why). Standard error carries the progress and the
estimated time left (one rewritten line on a terminal, a line per finished frame otherwise),
notes, and the line 'wrote PATH'. Unless the job keeps its frames, they are deleted once the
video exists.

Exit codes: 0 done; 1 the command line is wrong, or the job file holds a still picture;
2 the job file cannot be used (not a job file, newer format, invalid values, an HDR map that
is missing or changed, a folder of another job); 3 a file could not be read or written;
5 the render failed or was stopped.
";

pub(super) const IMAGE_COMPARE: &str = "\
Usage: pleochroma-cli image-compare REF.plraw RUN.plraw [--ref2 REF2.plraw]
                                    [--tonemap-from JOB.job.json] [--error-png FILE.png]
                                    [--json] [--out FILE]

Compares two renders of the same scene as a viewer would see them, for the render-acceleration
benchmark. The files are the PLRAW1 images that render and tilt-video write with --raw-out and
--progress-raw: the mean CIE XYZ of every pixel before the tone map, and the number of samples
behind it. REF is the reference, RUN the image under test; both need the same width and height.

Both images go through the render's own tone map (the ACES curve at exposure 1, the
keep-color rule for over-bright colors; the job's exposure is already part of the XYZ values)
into the color space of the written picture. The difference of two pixels is Delta E 2000
(CIEDE2000) between their display colors.

  --ref2 FILE          A second, independent reference of the same scene (rendered with
                       --sample-offset equal to the first one's samples). Adds the noise floor.
  --tonemap-from JOB   Take the color space of the pictures from this render job
                       (sRGB, Display P3 or Rec.2020). Without it the defaults of a new job
                       are used: sRGB.
  --error-png FILE     Write a false-color Delta E map: black 0, blue 1, green 2, yellow 5,
                       red 10 or more, in between linear. An 8-bit PNG.
  --json               Print JSON (keys sorted) instead of text.
  --out FILE           Write the report to FILE instead of printing it.

Report, one \"key: value\" line each (or the JSON keys of the same names):
  noise_floor_de.mean, noise_floor_de.p99
                       Mean and 99th percentile of Delta E between REF and REF2 (only with
                       --ref2).
  changed_area_pct     Percent of pixels whose Delta E between REF and RUN is above
                       max(1.0, noise_floor_de.p99); the threshold is 1.0 without --ref2.
  changed_threshold_de The threshold just used.
  worst_tile_de        The largest mean Delta E of any 16 x 16 tile (edge tiles may be smaller).
  glint_recall         The share of REF's glint pixels that are glint pixels in RUN; null (the
                       text report says no glints) when REF has none, for example when so many
                       pixels clip to white that the percentile is the brightest value. A glint
                       is a pixel brighter than the 99.9th percentile of the
                       image's display luminance and at least 4 times the median of its 5 x 5
                       neighbourhood (the borders repeat their edge pixels). RUN uses its own
                       percentile.
  samples_used         The sum of RUN's per-pixel sample counts.
  max_spp              The largest per-pixel count of RUN.
  samples_saving       1 - samples_used / (width x height x max_spp).
  mean_de, p99_de      Mean and 99th percentile of Delta E between REF and RUN.

Percentiles are nearest-rank: the value at rank ceil(p x n) of the sorted values. Everything is
deterministic: the same files give the same bytes.

Exit codes: 0 done; 1 the command line is wrong, or the images differ in size; 2 the job file
cannot be used; 3 a file could not be read (not a PLRAW1 image, or the wrong length) or written.
";

pub(super) const SAPPHIRE: &str = "\
Usage: pleochroma-cli sapphire --dopant ELEMENT=PPMA [--dopant ELEMENT=PPMA]...
                               [--atmosphere reducing|neutral|oxidizing|strongly_oxidizing]
                               [--growth melt|flux] [--fermi EV]
                               [--anneal reducing|oxidizing|beryllium]... [--path-mm MM] [--json]

Works out the growth chemistry of a lab-grown sapphire (corundum) and its color. The charge
state of every dopant follows from the Fermi level: the level the dopants, the native
vacancies and the free carriers settle at in the growth atmosphere, at the temperature where
the charge states freeze in (the growth temperature, or the last anneal's). The command
prints the conditions, the Fermi level, the charge states of each dopant, the native
vacancies, the crystal check and the color at a path, from the same model as the Material
Editor.

Every amount is in ppma of all atoms, whatever unit the Material Editor keeps the element in.
Elements: Ti, V, Cr, Mn, Fe, Co, Ni, Cu, Mo, Ru and Pd as dopants, and Mg, Be, Si and Ge as
co-dopants that move the Fermi level. Co-dopants go through --dopant too. An element that is
not offered is refused with the list.

  --dopant ELEMENT=PPMA
               A dopant and its amount in ppma of all atoms (for example Cr=20); repeat it for
               more elements, each once. At least one is needed.
  --atmosphere NAME
               The growth atmosphere: reducing, neutral (default), oxidizing or
               strongly_oxidizing (strongly-oxidizing is accepted too).
  --growth melt|flux
               The growth method: melt (default) or flux (a lower freeze-in temperature).
  --fermi EV   Fix the Fermi level, in eV above the valence band (0 to the band gap, 9.31).
               The charge states then follow your level, and the report says how much of a
               co-dopant (Mg, Be, Si or Ge) brings the dopants' own level there.
  --anneal reducing|oxidizing|beryllium
               An anneal after growth: it sets the atmosphere and temperature again, and the
               charge states settle there. Repeat it for several; each once.
  --path-mm MM The path through the stone for the color, in millimeters (default 5).
  --json       Print JSON instead of text: the same data in one object.

Text report: the growth method, atmosphere and freeze-in temperature (in degrees Celsius),
whether an anneal set them, the Fermi level used and the dopants' own; for each element its
charge states with their shares (shares above 0.5 %, and whether its levels are only
estimates); the native vacancies in ppma; with --fermi the co-dopant amount that reaches the
level; the crystal check (Passes, At Risk or Fails) with each reason and its rule; and the
unpolarised color in CIE L*a*b* under D65 and illuminant A, with the sRGB hex.

Examples:
  pleochroma-cli sapphire --dopant Ni=20 --dopant Cr=20 --atmosphere oxidizing
  pleochroma-cli sapphire --dopant Cr=40 --dopant Mg=5 --fermi 3.0 --json

Exit codes: 0 done; 1 the command line is wrong, or an element is not offered or the Fermi
level lies outside the band gap; 2 the model cannot be used.
";
