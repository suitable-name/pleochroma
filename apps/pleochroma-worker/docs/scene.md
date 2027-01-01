# pleochroma-worker — scene reference

What a scene carries over the wire and how the worker renders it: the engine, the estimator, the camera pan, the Stone Pose, the Stone Shadow and the Tray Reflection. The [README](../README.md) is the operator's reference; [`protocol.md`](protocol.md) describes how requests run.

## Ray-Traced Engine

`render --engine ray --samples 8` selects deterministic Ray-Traced rendering; use
1, 4, 8 or 16 anti-aliasing taps. `--engine path` selects the existing spectral
path tracer. Without `--engine`, the scene JSON choice is preserved. Legacy JSON
without `engine` keeps Path-Traced. Ray-Traced approximates tint and frost, and omits polarization, double images,
scattering and rounding; it renders color zones. Optical metrics trace their own rays with either engine.

Each scene carries the engine, "Stone Shadow" and "Tray Reflection" settings (protocol 41). Older peers are refused
at the handshake. Ray-Traced uses the independent four-storage-buffer GPU kernel
when permitted, with complete CPU fallback; `--only-cpu` never probes that kernel.
It skips spectral hybrid calibration and denoising. Remote live views, exports,
preview batches and durable still jobs use disjoint absolute AA tap ranges.
With "Stone Shadow" off and "Tray Reflection" at 0, durable Ray-Traced jobs use format 2 and Path-Traced jobs use format 1.
The shadow alone makes a still job use format 3; any job with "Tray Reflection" above 0 uses format 4, with or without the shadow.
A job whose stone has color zones carries them in the job file: format 5 for a Path-Traced job, format 10 for a Ray-Traced one. Durable worker jobs never carry zones, so these formats belong to the desktop app's queue and its exported scripts.
A job lit by a turned HDR map (a map rotation above 0 or "Turns with the Camera" on) uses format 6, whatever else it carries; an unturned HDR job keeps its format.
A job whose camera puts the stone off-centre (`SceneState::camera_pan` not `[0, 0]`) uses format 7, whatever else it carries, so an older reader refuses it instead of rendering the stone centred.
A job whose stone stands in a Stone Pose (`SceneState::stone_pose` not `[0, 0, 0]`) uses format 8, which wins over format 7 and every other format, so an older reader refuses it instead of rendering the stone as designed.

## Estimator

The stone estimator travels with each scene (`SceneState::estimator`, protocol 42). The worker renders with the estimator the viewer sends, never with its own process default,
on every CPU and GPU path (live view, final images, batches, jobs, live passes, tilt, the coordinator's lanes and `render`),
so a frame split between the viewer and workers runs one estimator. The apps send exit collection; a scene without the field
reads as branching. Where exit collection does not apply (an HDR map, Daylight with a Sun, a non-ideal surface,
the Tray Reflection, a stone with tools) the library renders branching on both engines. A worker's own path cache is not used
for a scene that runs exit collection, and the hybrid calibration cache keeps the two estimators apart.

## Camera pan

The camera pan travels with each scene (`SceneState::camera_pan`, protocol 43): where the stone sits in the picture, in image half-heights (`[0, 0]` is centred). Every camera the worker builds from a scene applies it (`Camera::with_pan`, after the roll), on every CPU and GPU path, so a frame split between the viewer and workers is framed alike. A non-finite component or one beyond `MAX_CAMERA_PAN` (4.0) is refused.

## Stone Pose

The Stone Pose travels with each scene (`SceneState::stone_pose`, protocol 44; `"stone_pose"` in a scene file, left out while it is `[0, 0, 0]`): the stone's tilt (0 to 180), turn and spin (0 to 360) in degrees, a rotation of the stone alone about the model origin while the tray, the lights, the environment map and the camera stay put. The tray follows the posed stone's lowest vertex. A non-finite component is refused ("stone pose must be finite"); any other value is clamped (tilt) or wrapped (turn, spin) into its range. The scene's planes stay as designed on the wire; a worker applies the pose once per request, after validation, and traces the posed scene: the planes and concave tools are rotated, the material carries its crystal axes, color zones and inclusions rotated with the stone (the inclusions stay in memory, so the scene's inclusion, play-of-color and second-axis effects are cleared and nothing is applied twice), the girdle frosting is resolved on the stone as designed into explicit frosted planes, and the facet scratches keep their direction relative to the stone. Every path that traces applies it: streamed and coordinator-own-lane renders, batch items, live passes, durable jobs and `render`. The Stone Shadow and the Tray Reflection are resolved from the posed stone. A coordinator forwards the scene as received, so each joined worker poses its own copy. Tilt-curve requests ignore the pose and use the stone as designed. A scene without the field reads as unposed and renders as before.

## Stone Shadow

"Stone Shadow" is off by default. Workers build the map locally, once per request, at the quality the request's intent picks: Preview for a `RenderRequest` with the `Interactive` intent (the live viewport, whose samples are summed with the viewer's own Preview half) and Final for a `RenderRequest` with the `Batch` intent, final images, batch items, jobs and live passes (the adaptive export's chunks). The requesting render retains the map while tracing; the protocol carries only the setting. It requires studio lighting with a backdrop, and a stone that is closed: a request whose map cannot be built is refused with an error naming the reason, never rendered without the shadow. A graphics card that cannot sample the map leaves the render to the CPU. The path cache declines it (the pass is still rendered, with the shadow, only without the cache).

## Tray Reflection

"Tray Reflection" (`tray_reflection`, 0 to 1, default 0 = off) is the head-on reflectance of the surface under the stone; about 0.04 looks like black acrylic with the Black backdrop, 1 is a mirror, and glancing views reflect more. It works together with the Stone Shadow and has the same scope: a studio light with a backdrop, a closed stone. The worker validates the value as finite and within 0 to 1, builds the mirror from the stone's own geometry once per request, and refuses a request it cannot serve with an error naming the reason ("Tray reflection needs a studio light with a backdrop." or "Tray reflection needs a closed, nondegenerate stone."). The path cache declines it ("Path cache off: the tray reflection needs paths the cache does not keep."), and with the Spectral GPU renderer a graphics card that cannot run it leaves the render to the CPU ("Tray reflection is traced on the CPU on this graphics card."); Ray-Traced GPU rendering always runs it.
