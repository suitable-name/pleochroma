# Pleochroma for Android

The phone and tablet app: a touch-first [Slint](https://slint.dev) UI over
`pleochroma-mobile-core` (the shared, UI-free core), packaged as a Gradle project with a thin
Kotlin `NativeActivity` shim. The same UI also runs in a desktop window for development
(the desktop preview, below).

**Status.** Public on
[Google Play](https://play.google.com/store/apps/details?id=com.indicatrixsuite.mobile). Anyone can also build the app and install it on their own
Android phone or tablet: a debug APK from Android Studio or from `gradlew assembleDebug` plus
`adb install` (see "Build and run"). The same UI also runs in a desktop window with the
preview, no device needed.

## Screenshots

Phone (390 x 800):

<table>
<tr>
<td><img src="../../assets/mobile/phone_library.png" width="220" alt="Library"></td>
<td><img src="../../assets/mobile/phone_design_solid.png" width="220" alt="Design, Solid view"></td>
<td><img src="../../assets/mobile/phone_design_diagram.png" width="220" alt="Design, Diagram view"></td>
<td><img src="../../assets/mobile/phone_design_render.png" width="220" alt="Design, Render view"></td>
<td><img src="../../assets/mobile/phone_tiers_sheet.png" width="220" alt="Design, Tiers sheet"></td>
</tr>
<tr>
<td><img src="../../assets/mobile/phone_stone.png" width="220" alt="Design, Stone tab"></td>
<td><img src="../../assets/mobile/phone_light.png" width="220" alt="Design, Light tab"></td>
<td><img src="../../assets/mobile/phone_checks.png" width="220" alt="Design, Checks tab"></td>
<td><img src="../../assets/mobile/phone_cut.png" width="220" alt="Cut"></td>
<td><img src="../../assets/mobile/phone_more.png" width="220" alt="More"></td>
</tr>
</table>

Tablet, landscape (1280 x 800):

<img src="../../assets/mobile/tablet_library.png" width="640" alt="Library on a tablet">
<img src="../../assets/mobile/tablet_design_render.png" width="640" alt="Design, Render view on a tablet">
<img src="../../assets/mobile/tablet_cut.png" width="640" alt="Cut on a tablet">

The pictures come from the desktop preview: `cargo ui-screens-mobile` (from the repository
root) rewrites `assets/mobile/`.

```
apps/pleochroma-mobile-android/
  src/android_entry.rs        android_main: logging, Slint backend, platform, run()
  src/platform_android/       the Platform implementation over JNI (Rust side)
  src/run.rs, src/design/...  the run loop and the Rust side of each screen
  ui/                         the Slint UI
  android/                    the Gradle project (Kotlin side, manifest, cargo-ndk task)
```

Package and application id: `com.indicatrixsuite.mobile`. version name and code as `android/app/build.gradle.kts` states them,
minSdk 28, targetSdk 37, compileSdk 37, ABI `arm64-v8a`.

## One-time setup (Windows)

1. **Android Studio** (current stable) with, from the SDK Manager: Android SDK Platform 37
   (the `compileSdk` and `targetSdk`),
   Build-Tools (current), and **NDK r30** (side by side). The Gradle daemon asks for a
   JetBrains JDK 21 (`gradle/gradle-daemon-jvm.properties`; the foojay resolver downloads it
   when none is installed, and the JDK bundled with Android Studio, `<Android Studio>\jbr`,
   also fits). The Java and Kotlin sources compile for Java 17.
2. **Rust target and cargo-ndk:**
   ```
   rustup target add aarch64-linux-android
   cargo install cargo-ndk --version 4.1.2 --locked
   ```
   For an emulator also `rustup target add x86_64-linux-android`.
3. **Environment variables** (user level, then restart Android Studio and shells):
   - `ANDROID_HOME` = the SDK directory, e.g. `C:\Users\<you>\AppData\Local\Android\Sdk`
   - `ANDROID_NDK_HOME` = `%ANDROID_HOME%\ndk\<r30 version folder>`
   - `JAVA_HOME` = a JDK 17 or newer directory (the Slint Android backend's build script runs
     `javac` and D8 against the platform's `android.jar`)
   - `ANDROID_JAR` = `%ANDROID_HOME%\platforms\android-37.0\android.jar`, needed for
     cargo commands you run yourself: the Slint build script cannot find a platform folder
     named `android-37.0` on its own and panics with "No Android platforms found". The
     Gradle cargo tasks set it automatically.
4. Skia is compiled from source on the first Rust build and needs host `clang`, Python and
   `ninja` on `PATH`. The first build is slow (tens of minutes); later builds are
   incremental. If the Windows-host cross build fails, build in WSL2 or on the Linux worker.
5. **Gradle wrapper.** The repository carries `gradle/wrapper/gradle-wrapper.properties`
   (Gradle 9.6.0) but **not** `gradle-wrapper.jar` or the `gradlew` scripts. Open
   `android/` in Android Studio once and let it sync: it creates them. (Alternatively run
   `gradle wrapper` in `android/` with any installed Gradle.)

Versions: Gradle 9.6.0, AGP 9.4.1 with its built-in Kotlin (no Kotlin plugin), and
`androidx.core` 1.15.0. `gradle.properties` carries no compatibility flags, so the build
uses AGP 9's defaults and the new variant API; keep it that way when Android Studio offers
an upgrade (its upgrade assistant adds `android.newDsl=false` and similar flags, which
only bring the deprecation warnings back).

## Build and run

**Android Studio:** open `apps/pleochroma-mobile-android/android`, pick a device
(USB debugging on) and press Run. The Gradle task `cargoBuildDebug` runs
`cargo ndk -t arm64-v8a -o app/src/main/jniLibs build -p pleochroma-mobile-android
--profile android-dev` from the repository root before every assemble, so the APK always carries a fresh library.

**Command line**, from `apps/pleochroma-mobile-android/android`:
```
gradlew assembleDebug
adb install -r app\build\outputs\apk\debug\app-debug.apk
adb shell am start -n com.indicatrixsuite.mobile/.MainActivity
```
For the emulator add `-PrustAbis=arm64-v8a,x86_64`. A release build is
`gradlew assembleRelease` (or `bundleRelease`), which builds the Rust library with
`--profile android-release`; the result is unsigned, signing and Play upload are the
owner's job.

**Rust only** (to see compiler errors without Gradle), from the repository root:
```
cargo ndk -t arm64-v8a build -p pleochroma-mobile-android --profile android-dev
```
The output is `target\aarch64-linux-android\android-dev\libpleochroma_mobile_android.so`.

**Page size.** Play requires 16 KB page support for updates from 2027-02-01. NDK r28+
links 16 KB aligned by default. Verify a built library with
`llvm-objdump -p libpleochroma_mobile_android.so` (every `LOAD` line should say
`align 2**14`) and an APK with `zipalign -c -P 16 4 app-debug.apk`.

## Logs

```
adb logcat -s pleochroma slint
```
`pleochroma` carries the app's own `log` output, the `tracing` events of the shared
crates (default level `info`) and Rust panics with a backtrace (addresses only in release
builds, which are stripped). `slint` is Slint's own tag.

## Developer options

Developer options are hidden and last for one app session only. On **More > About**, tap the
app name and version block five times, each tap within 2 seconds of the previous one. From the
third tap a toast counts the taps left; the fifth opens the page. While they are on, **Developer**
is the last row of the APP group on More. After any app start they are locked again. Back goes
from the log viewer to the page, and from the page to About or More, wherever it was opened.

- **Tracer log.** A switch. While it is on, the app writes what the renderer and the graphics
  card do to `files/logs/tracer-<date>-<time>.log` (UTF-8, one line per event with the time
  since the app started, flushed per line). The file is created the first time the switch goes
  on in a session; switching off and on again appends to it. At 8 MB the file ends with "log
  size limit reached", the switch turns off, and switching on again continues in
  `tracer-<date>-<time>-2.log`. If the device storage is full the switch turns off and a toast
  says so. The log holds facet counts, the material class and the built-in material name or
  "custom", never a design title, designer, library entry, file name or path, remote address or
  name, pairing data, credential, clipboard text or panic message (a panic line carries its
  source location and thread; only locations in graphics code add the message). Logcat stays at
  `info`.
- **Logs.** The list shows tracer, crash, interrupted and probe logs, newest first. Select all
  ticks the text logs; **E-mail selected** and **Delete selected** work on the ticked files,
  **Delete all logs** on every file. The file being written shows a lock: it can be e-mailed, and
  deletes skip it until the switch is off. At most the 10 newest tracer logs and 20 MB in total
  are kept; the app prunes at start.
- **E-mail.** The app zips the ticked logs with `device.txt` (model, SoC, GPU, driver, Android
  version, RAM; no account, no `ANDROID_ID`, no serial) in memory, writes the zip to
  `cache/mail/` and opens your mail app addressed to pleochroma@gussek.eu with the subject
  "Pleochroma logs · version · device · GPU". Nothing is sent until you send it. More than 15 MB
  is refused: select fewer logs. Mail files older than one hour are deleted at start.
- **GPU probe.** Builds every shader of both renderers on its own thread and traces one tiny
  picture with each, in 8 groups, and writes `probe-<date>-<time>.log` whether or not the tracer
  log is on. It stops the live render first; no render or export starts until it ends. Cancel is
  checked between stages; it is off while an export runs.
- **Crash notes.** The app always keeps a one-line note of the graphics step in progress
  (`files/logs/gpu-steps`). At the next start it compares the note with Android's record of why
  the last process ended (API 30+; API 28 and 29 compare two starts in a row). A crash in a
  graphics step writes `crash-<date>-<time>.log`, saves the ANR text or the native crash
  snapshot, and makes Ray-Traced use the CPU until you choose Device GPU by hand, update the app
  or the system changes. A **Last Start** sheet says so, with **Details** to open the log. Other
  endings write an `interrupted-` log and change nothing.
- **Crash snapshot.** A native crash can leave `crash-snapshot-<date>-<time>.pb`, Android's
  binary tombstone (at most 2 MB). It holds memory and register snippets of the app, which can
  include design text, so it is not part of Select all and has its own tick box; it opens in no
  viewer and leaves the device only by e-mail.
- **Debug builds** also show a **Crash in a GPU step** row for testing the notes.
- **Device transfer.** `logs/` and `diagnostics.toml` are excluded from device-to-device
  transfer (`data_extraction_rules.xml`); backup is off.

### Shader cache and its guard

On devices whose graphics card offers pipeline caches, compiled Path-Traced shaders are kept in
`cache/gpu-pipelines` (Android may clear the cache folder; the next start is only slower). After
a confirmed crash while loading, creating or saving the cache, the next start deletes the folder
and runs without it. A second such crash under the same app version and system build switches the
cache off for that pair; a new app version or system build clears the guard. The render
settings and Render Details say which of the four states applies: on, off for this start, off on
this device, or not offered by the graphics card. A crash in the cache never marks the engine,
so Ray-Traced keeps the GPU.

## Desktop preview

The same UI in a desktop window at a phone or tablet size, with file pickers from `rfd`:
```
cargo run -p pleochroma-mobile-android --features desktop-preview --bin pleochroma-mobile-preview -- --size 390x800
```
(from the repository root). It exercises the UI and the core, not the Android services.

## How the Android services work

The Kotlin `MainActivity` is the NativeActivity instance, so Rust calls its public methods
by name over JNI (`src/platform_android/mod.rs`): `openDocuments`, `createDocument`,
`share`, `keepPictureCopy`, `printHtml`, `setClipboardText`, `keepScreenOn`, `thermalHeadroom`, `openUrl`,
`cacheDirPath`, `systemPowerSave`, `networkMetered` (1 metered, 0 unmetered, -1 unknown),
`setBackTarget`, and `storeRemoteCredentials` / `loadRemoteCredentials` /
`forgetRemoteCredentials` (the Keystore-wrapped remote credentials; Forget Server deletes the
encrypted file and the Keystore key `pleochroma.remote.credentials.v1`). Most return `null` or a
message for the user; `loadRemoteCredentials` returns the bundle, or lets a Java exception
escape, which Rust reports as "enroll again". `keepPictureCopy` runs before the share sheet
opens for an exported picture, so the picture stays when sharing is cancelled: on Android 10
and later it goes to Pictures/Pleochroma through MediaStore (no permission, shown in the
gallery, a name already there gets a number), on Android 9 to the app's own Pictures folder
(`Android/data/<package>/files/Pictures/Pleochroma`, removed with the app). It answers
`place=` or `error=` lines, and the export sheet names the place.
Answers to asynchronous requests (pick, save) come back through three `native*` functions
(`src/platform_android/natives.rs`) tagged with the request id, and Back commits through two
more (`src/platform_android/back.rs`); files that other apps send
("Open with", "Share to") use request id 0 and are held until the UI registers its
handler. Limits on files read from other apps: 64 MiB per file, 256 MiB per request, 2,000
design files per picked folder.

## Privacy controls

The app asks for two normal permissions only: `INTERNET` and `ACCESS_NETWORK_STATE`.
Automatic backup is off (`allowBackup="false"`). These controls remove what the app stores:

- **Forget Server** (Remote page) asks first, then deletes the stored pairing credentials
  with the Android Keystore key that protects them, and clears the saved server name and
  address. Pairing again needs a new pairing code.
- **Clear Recent Items** (More page) empties the list of recently opened designs (at most
  10 are kept); the designs themselves are not deleted.
- **Delete All Cutting Progress** (Preferences, and the Cut menu) asks first, then deletes the
  done marks of every design on the device, not only those of the open design.
- **WebView metrics opt-out.** Printing creates a system WebView. The manifest sets
  `android.webkit.WebView.MetricsOptOut`, so the WebView does not upload usage and crash
  metrics to Google, even when device-level usage and diagnostics are on.

## Render controls

In **Design > Render**, open **Settings** for the **Renderer**, **Compute**, and
**Quality** dropdowns. A fresh install starts on Ray-Traced, which finishes in a
moment. Choose Path-Traced or Ray-Traced, an on-device backend or
**Remote · Upload Scene**, and Draft, Normal or Fine directly. Automatic stays
on-device; choosing Remote explicitly starts the remote workflow. The settings
tray also contains Light and, for Path-Traced, Denoise.

Pause/Resume (Cancel for Remote), Retry and Export remain in the compact render
bar. Opening Settings expands a small editor preview, and the tray scrolls when
space is limited. Android Back dismisses a dropdown before closing the tray.
Progress and the actual backend remain visible in the normal-size preview.

## Licenses

More > About > Licenses shows the SIL Open Font License of the Noto Sans font that draws the text in pictures. The app compiles the text in (`pleochroma_text::LICENSE_TEXT`, the file `crates/pleochroma-text/fonts/OFL.txt`), so the page needs no network and no file on the phone.

## Known limitations

- **Ray-Traced and Path-Traced.** The Render page offers both engines. Ray-Traced
  finishes after fixed AA taps: Draft/Normal/Fine use 1/4/8 taps, and export uses
  16. Fire traces three fixed indices; this is an approximation, with no
  birefringent doubling, polarization, scattering or edge
  rounding. Ray-Traced has
  no denoising. Its device GPU route supports every material class with a
  1,048,576-pixel limit and at least four storage bindings; Path-Traced retains
  its 262,144-pixel GPU limit. Unsupported device workloads use the processor.
  When the GPU driver cannot build a Path-Traced kernel for one kind of stone, stones
  of that kind are traced on the processor for the rest of the session (the status
  line says so), and other stones keep the GPU.
  A color-zoned stone shows its zones under both engines. Under Ray-Traced it is traced on the CPU,
  because the GPU Ray-Traced kernel has no zone tables, and the backend line says so.
  Remote Ray-Traced needs peers on the same protocol version. Device image quality,
  driver behavior, thermal behavior and timing still require owner validation;
  no measured speedup is claimed here.

- **Color variants: pick only.** The Stone tab's Body Color page lists Material Default,
  the built-in color variants of the material (Rubellite for a tourmaline, Pink for a sapphire, and so on),
  a variant that the design file carries (made or saved on the desktop or in the browser,
  shown under its own name), the nine generic presets only for a material with one color in
  every direction, and a "Legacy" row for an old single color on a pleochroic material. A
  variant keeps the stone's pleochroism (one color per direction) and replaces only the
  color, in one undo step. A variant's swatch is the face-up color of the stone through the
  table with the material's default Crystal Axis. A design with no material name lists no
  variants. A "Custom Color" saved in the design is listed (it stays as it is)
  but there is no color editor on the phone and no way to save a variant: edit and save
  variants in the desktop or the browser app. This is not the history "variants" of a
  design (the saved alternative versions).
- **No TalkBack.** Slint exposes no accessibility tree on Android.
- **Device validation.** Deep Solve, session history with saved variants, concave editing,
  Optimize, Retarget and on-device GPU rendering need owner-run validation on a phone or
  tablet. Optimize and Retarget are in the default feature `validated-design-search`, and
  the on-device GPU route in the default feature `device-gpu`.
- **Remote rendering.** Authenticated sessions support coordinator DisplayOnly and
  explicit FullData, with analytic lighting or the device's effective HDR map (sent once
  as an exact versioned float asset to endpoints that advertise HDR). PNG export works in
  both modes (a coordinator delivers the finished picture for DisplayOnly) and is limited
  to 1,048,576 pixels. A live session that is interrupted reconnects by itself and restarts
  from sample zero; if the process is killed it does not survive. **Send To Server** (export
  sheet, Remote backend) stores a durable job on the endpoint instead; it keeps rendering
  after the phone disconnects, and Remote > Server Jobs lists, saves, cancels and deletes
  it. On a metered network, sessions that move many megabytes are refused unless Allow
  Metered Networks is on (the permission `ACCESS_NETWORK_STATE` reads the network
  state). Server jobs refuse color-zoned materials, and a worker renders them on its CPU
  lane. Automatic rendering stays on-device. Remote paths need validation against a
  real coordinator and worker.
- **External mouse wheel.** Slint 1.19.1 forwards a mouse wheel or a trackpad scroll to the
  app as a scroll event (its Android adapter had a `todo!()` there before, which the vendored
  copy of `i-slint-backend-android-activity` answered as unhandled). The vendored copy now
  carries upstream's code for it unchanged. Scrolling by wheel has not been tried on a device.
- **Back navigation validation.** API 33+ uses the app-owned dispatcher paired with
  the pinned Slint backend ownership patch; API 28–32 retains the legacy key route.
  Root navigation belongs to Android, and cancelled predictive gestures do not commit
  navigation. Device validation remains required on API 28/32, 33, 34/35 and 36,
  Pixel and Samsung, gesture/three-button navigation, IME, rotation and rapid actions.
  See `vendor/slint-android-activity-1.19.1/PATCH.md`; do not independently change the
  manifest ownership metadata or dispatcher opt-in.

- **Soft keyboard.** Slint drives the keyboard through its own Java helper; numeric entry
  uses the app's own keypad, not the system numeric keyboard.
- **Printing** renders the cutting sheet in an off-screen `WebView`; the system print
  dialog's preview is the check that it came out right.
