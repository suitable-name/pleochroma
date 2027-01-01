//! Calls into the Kotlin `MainActivity` (the scanner and the browse). Android keeps the
//! activity from `nativeAttachActivity`; the desktop preview has no scanner or browse.

use jni::{
    Env, EnvUnowned, JValueOwned,
    errors::{LogErrorAndDefault, Result as JniResult},
    jni_sig, jni_str,
    objects::{JObject, JString},
    refs::{Global, Reference},
    sys::jint,
    vm::JavaVM,
};
use std::sync::{Arc, Mutex, PoisonError};

/// The activity, set by `MainActivity.onCreate` and cleared by `onDestroy`. The reference
/// is shared, so a call never holds the lock while it waits for Kotlin.
static ACTIVITY: Mutex<Option<Arc<Global<JObject<'static>>>>> = Mutex::new(None);

/// Runs `call` on the activity; a sentence from Kotlin (`String?` result) is the error.
fn with_activity(
    call: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> JniResult<Option<String>>,
) -> Result<(), String> {
    call_activity(call)?.map_or(Ok(()), Err)
}

/// Runs `call` on the activity and returns what it returns.
fn call_activity<T>(
    call: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> JniResult<T>,
) -> Result<T, String> {
    // The call can wait for the UI thread for seconds; the lock is not held meanwhile,
    // or `nativeAttachActivity` of a recreated activity would wait behind it.
    let activity = ACTIVITY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let Some(activity) = activity else {
        return Err("The app is not ready yet. Try again in a moment.".to_owned());
    };
    let vm = JavaVM::singleton().map_err(|error| error.to_string())?;
    vm.attach_current_thread(|env| call(env, activity.as_obj()))
        .map_err(|error| error.to_string())
}

/// Reads the `String?` a Kotlin service method returned.
fn read_string(env: &Env<'_>, value: JValueOwned<'_>) -> JniResult<Option<String>> {
    let object = value.l()?;
    if object.is_null() {
        return Ok(None);
    }
    let text = env.cast_local::<JString>(object)?;
    Ok(Some(text.try_to_string(env)?))
}

/// `startQrScan(): String?`: opens the QR scanner.
pub(super) fn start_qr_scan() -> Result<(), String> {
    with_activity(|env, activity| {
        let value = env.call_method(
            activity,
            jni_str!("startQrScan"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?;
        read_string(env, value)
    })
}

/// `ensureLocalNetwork(): Int`: 1 when the app may use the local network already (or
/// the Android version asks for nothing), 0 when the system dialog was opened (the answer
/// comes back through `nativeLocalNetworkAnswered`), anything else when Kotlin could not
/// ask.
pub(super) fn ensure_local_network() -> Result<bool, String> {
    let code = call_activity(|env, activity| {
        env.call_method(
            activity,
            jni_str!("ensureLocalNetwork"),
            jni_sig!("()I"),
            &[],
        )?
        .i()
    })?;
    match code {
        1 => Ok(true),
        0 => Ok(false),
        _ => Err("the permission request could not be started".to_owned()),
    }
}

/// `startRediscovery(): String?`: starts browsing for the paired computer.
pub(super) fn start_rediscovery() -> Result<(), String> {
    with_activity(|env, activity| {
        let value = env.call_method(
            activity,
            jni_str!("startRediscovery"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?;
        read_string(env, value)
    })
}

/// `stopRediscovery(): String?`: stops browsing and releases the multicast lock.
pub(super) fn stop_rediscovery() -> Result<(), String> {
    with_activity(|env, activity| {
        let value = env.call_method(
            activity,
            jni_str!("stopRediscovery"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?;
        read_string(env, value)
    })
}

/// `private external fun nativeAttachActivity()` in `MainActivity.kt`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_indicatrixsuite_mobile_MainActivity_nativeAttachActivity<
    'caller,
>(
    mut unowned: EnvUnowned<'caller>,
    this: JObject<'caller>,
) {
    unowned
        .with_env(|env| -> JniResult<()> {
            let global: Global<JObject<'static>> = env.new_global_ref(&this)?;
            *ACTIVITY.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(global));
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

/// `private external fun nativeDetachActivity()` in `MainActivity.kt`: the activity is
/// destroyed, so Rust lets go of its global reference.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_indicatrixsuite_mobile_MainActivity_nativeDetachActivity<
    'caller,
>(
    mut unowned: EnvUnowned<'caller>,
    _this: JObject<'caller>,
) {
    unowned
        .with_env(|_env| -> JniResult<()> {
            // A call in flight keeps its own reference until it returns.
            *ACTIVITY.lock().unwrap_or_else(PoisonError::into_inner) = None;
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

/// `private external fun nativeRediscoveryEnded()` in `MainActivity.kt`: the browse ended
/// (by itself, or because it was stopped) and the multicast lock is released.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_indicatrixsuite_mobile_MainActivity_nativeRediscoveryEnded<
    'caller,
>(
    mut unowned: EnvUnowned<'caller>,
    _this: JObject<'caller>,
) {
    unowned
        .with_env(|_env| -> JniResult<()> {
            super::rediscovery_ended();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}

/// `private external fun nativeLocalNetworkAnswered(granted: Int)` in `MainActivity.kt`:
/// the user answered the system dialog for the local network (1 yes, 0 no). Called on
/// Kotlin's UI thread; it only records the answer and queues the work for the UI thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_indicatrixsuite_mobile_MainActivity_nativeLocalNetworkAnswered(
    _env: EnvUnowned<'_>,
    _this: JObject<'_>,
    granted: jint,
) {
    super::local_network_answered(granted != 0);
}

/// `private external fun nativeServiceFound(name, version, ca, addresses)` in
/// `MainActivity.kt`: one service of the browse. The values are public (a name, the
/// protocol version, a CA tag, addresses); nothing secret is in them.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_indicatrixsuite_mobile_MainActivity_nativeServiceFound<
    'caller,
>(
    mut unowned: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    name: JString<'caller>,
    version: JString<'caller>,
    ca: JString<'caller>,
    addresses: JString<'caller>,
) {
    unowned
        .with_env(|env| -> JniResult<()> {
            let name = name.try_to_string(env)?;
            let version = version.try_to_string(env)?;
            let ca = ca.try_to_string(env)?;
            let addresses = addresses.try_to_string(env)?;
            super::service_found(&name, &version, &ca, &addresses);
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
}
