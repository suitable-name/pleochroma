//! Files that macOS hands over: a double-click in Finder, "Open With" and a drop on the Dock
//! icon.
//!
//! The system sends them as the message `application:openURLs:` to the application's delegate.
//! Winit owns that delegate and has no method for the message, and the program must not put a
//! delegate of its own in its place (winit panics at the next event then). So the method is
//! added to the class of winit's delegate, before the event loop runs. The files go to
//! [`hand_over`], which is the same on every system.

use std::path::PathBuf;

use objc2::{
    MainThreadMarker,
    runtime::{AnyClass, AnyObject, Imp, Sel},
    sel,
};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL, NSUserDefaults};

use super::startup_file::hand_over;

/// Lets the window system's application delegate answer `application:openURLs:`.
///
/// `false`, and logged, when it cannot.
pub(super) fn install() -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        tracing::warn!("Files from Finder are not received: this is not the main thread");
        return false;
    };
    ignore_the_command_line();
    let Some(delegate) = NSApplication::sharedApplication(mtm).delegate() else {
        tracing::warn!("Files from Finder are not received: there is no application delegate");
        return false;
    };
    let object: &AnyObject = (*delegate).as_ref();
    let class = object.class();
    let message = sel!(application:openURLs:);
    if class.instance_method(message).is_some() {
        tracing::warn!(
            "Files from Finder are not received here: the application delegate answers \
             `application:openURLs:` itself"
        );
        return false;
    }
    // SAFETY: `open_urls` has the signature that the message and the type encoding `v@:@@` name
    // (no result; receiver, selector, application, array), the class lives as long as the
    // program, and the class has no method of this name that would be replaced.
    let added = unsafe {
        objc2::ffi::class_addMethod(
            std::ptr::from_ref::<AnyClass>(class).cast_mut(),
            message,
            std::mem::transmute::<
                unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut NSArray<NSURL>),
                Imp,
            >(open_urls),
            c"v@:@@".as_ptr(),
        )
    }
    .as_bool();
    if !added {
        tracing::warn!("Files from Finder are not received: the method could not be added");
    }
    added
}

/// Stops `AppKit` from reading the command line. It would send `open --args file.psdd`, and even
/// `--log`, as files to open, and the design named there would open twice.
fn ignore_the_command_line() {
    let key = NSString::from_str("NSTreatUnknownArgumentsAsOpen");
    let answer = NSString::from_str("NO");
    let value: &AnyObject = &answer;
    let defaults = NSDictionary::from_slices(&[&*key], &[value]);
    // SAFETY: the dictionary maps a setting's name to a string, which is what the registration
    // domain holds.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
}

/// The method itself: the files of `urls` go to [`hand_over`]. What is no file is left out.
///
/// # Safety
///
/// `urls` is null or points to an array that lives for the whole call.
unsafe extern "C-unwind" fn open_urls(
    _this: *mut AnyObject,
    _cmd: Sel,
    _app: *mut AnyObject,
    urls: *mut NSArray<NSURL>,
) {
    // SAFETY: the system passes the array of the message, which lives for the whole call, or
    // nothing.
    let Some(urls) = (unsafe { urls.as_ref() }) else {
        return;
    };
    let paths: Vec<PathBuf> = (0..urls.count())
        .filter_map(|index| urls.objectAtIndex(index).to_file_path())
        .collect();
    if let Some(handed) = hand_over(paths) {
        tracing::debug!(?handed, "The system handed over files");
    }
}
