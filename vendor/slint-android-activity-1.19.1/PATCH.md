# Pinned Android Back ownership patch

Source: crates.io `i-slint-backend-android-activity` **1.19.1**, upstream
<https://github.com/slint-ui/slint>. The package version, dependencies, copyright
headers and LICENSES are retained. Only this backend package is locally patched;
the renderer and other Slint crates remain upstream dependencies.

This copy was made from the 1.19.0 copy by applying upstream's own changes between 1.19.0 and
1.19.1 (the diff of the two pristine crates) onto it. Those are the version numbers in
`Cargo.toml` and mouse-wheel scrolling: the adapter enables the scroll axes, turns a
`MotionAction::Scroll` into a `PointerScrolled` event (`scroll_delta_for_event`, in the included
`androidwindowadapter_input.rs`) and reads the distance per wheel notch from two new methods of
the Java helper (`scroll_factors`). Apart from the local edits below, every file equals pristine
1.19.1 (checked by a diff of the split files joined again). The 1.19.0 copy itself was a
three-way merge from the patched 1.18.1 copy.

`application-owned-back.patch` (regenerated against pristine 1.19.1) contains the behavior change
proposed for upstream: an Activity metadata boolean, `dev.slint.applicationOwnsBack`, default
false, skips the backend's API 34+ dispatcher registration. Apps opting in own registration,
root navigation, IME handling and committed Back delivery. Pleochroma opts in and
provides that owner in BackNavigationController.

Legacy Back with a toolkit popup open dispatches Escape to dismiss the popup and
consumes that physical Back sequence, including repeats and release. Ordinary Back
retains upstream handling, including rejection at the app root. This preserves
dropdown-first navigation on API 28–32 as well as the app-owned API 33+ route.

Gone with 1.19.1: the local edit that answered `MotionAction::Scroll` as unhandled. Upstream
1.19.0 had a `todo!()` there, which a mouse wheel or a trackpad scroll would have reached;
upstream 1.19.1 handles the scroll, and this copy carries that code unchanged.

Two mechanical source moves keep each Rust file below 800 lines without changing
module visibility: androidwindowadapter.rs includes androidwindowadapter_input.rs
at the `long_press_timeout` boundary; javahelper.rs includes javahelper_callbacks.rs at the
`callback_update_text` boundary. Included sources have the same lexical module/import scope.
No Cargo registry file was edited.

A second local edit, in `java/SlintAndroidJavaHelper.java` (`onCreateInputConnection`): when the
focused Slint field is a password field (`InputType.password`, which the backend maps to
`TYPE_CLASS_TEXT | TYPE_TEXT_VARIATION_PASSWORD`), the editor info also carries
`IME_FLAG_NO_PERSONALIZED_LEARNING`, so a keyboard that honors it does not learn what is typed
(the one-time pairing token of the Remote page). Upstream 1.19.1 still sets only
`IME_FLAG_NO_EXTRACT_UI`. While a Material `LineEdit` shows its text through the reveal icon it
is a plain text field again and the flag is not set. Not in `application-owned-back.patch`.

Remove the Cargo patch after an upstream release supplies the ownership switch and
the device navigation matrix passes. This 1.19.1 copy has not been built or tested on a device.
